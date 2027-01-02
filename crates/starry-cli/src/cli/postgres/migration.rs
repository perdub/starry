use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::process::Stdio;

use starry_core::{StarryConfig, postgres::DatabaseBinding};

use super::{EXPORT, Error, RESTORE, database_command, runtime_compose};
use crate::cli::{docker, network};

pub(super) fn run(
    config: &StarryConfig,
    path: &Path,
    service: &str,
    source_id: &str,
    project: &str,
    expected: Option<&str>,
) -> Result<(), Error> {
    docker::validate_project(project)?;
    let spec = config.services.get(service).ok_or("Unknown service")?;
    let [host] = spec.placement.hosts.as_slice() else {
        return Err("Database migration requires a service placed on exactly one host".into());
    };
    let binding = spec
        .placement
        .database
        .as_ref()
        .ok_or("Service has no database binding")?;
    let target = config.postgres_instance(host, binding)?;
    let mut previous = config.clone();
    previous
        .services
        .get_mut(service)
        .expect("existing service")
        .placement
        .database
        .as_mut()
        .expect("existing binding")
        .instance = Some(source_id.into());
    previous.validate()?;
    let source_binding = previous.services[service]
        .placement
        .database
        .as_ref()
        .expect("existing binding");
    let source = previous.postgres_instance(host, source_binding)?;
    if source == target {
        return Err(
            "Update the service's database instance in YAML to a different target first".into(),
        );
    }

    let app = App {
        config,
        path,
        host,
        project,
        service,
    };
    let mut review = serde_yaml_ng::to_string(config)?;
    review.push_str(&format!("\n{service}\n{}\n{}\n", source.id, target.id));
    let token = app.capture(PLAN, &[], &review)?;
    let token = token.trim();
    if expected.is_none() {
        println!("move {} from {} to {}", binding.name, source.id, target.id);
        println!("stop {service} on {host} in project {project}");
        println!("restore into an empty target and keep the original database");
        println!("plan {token}");
        return Ok(());
    }
    if expected != Some(token) {
        return Err("Migration plan has changed; review db migrate again".into());
    }

    let from = runtime_compose(&previous, host, path)?;
    super::provision(config, path, &target, binding)?;
    let to = runtime_compose(config, host, path)?;
    let mut backup = tempfile::tempfile()?;
    app.execute(BEGIN, &[token], "")?;
    let mut stopped = false;
    let mut frozen = false;
    let mut switched = false;
    let result = (|| -> Result<(), Error> {
        if app.capture(PLAN, &[], &review)?.trim() != token {
            return Err("Application changed after the migration plan was reviewed".into());
        }
        stopped = true;
        app.execute(COMPOSE_ACTION, &["stop"], &from)?;
        frozen = true;
        database_step(config, path, &source, binding, token, FREEZE)?;
        let mut export = database_command(config, path, &source, EXPORT, &[&binding.name])?;
        let mut child = export.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
        let copied = std::io::copy(&mut child.stdout.take().expect("piped stdout"), &mut backup);
        if !child.wait()?.success() {
            return Err("PostgreSQL migration export failed".into());
        }
        if copied? == 0 {
            return Err("PostgreSQL migration export produced an empty archive".into());
        }
        backup.seek(SeekFrom::Start(0))?;
        let mut restore = database_command(
            config,
            path,
            &target,
            RESTORE,
            &[&binding.name, &binding.user],
        )?;
        if !restore
            .stdin(Stdio::from(backup.try_clone()?))
            .status()?
            .success()
        {
            return Err("PostgreSQL migration restore failed".into());
        }
        database_step(config, path, &target, binding, token, VERIFY)?;

        network::private_up(config, host, path)?;
        app.execute(SWITCH, &[], "")?;
        // After this boundary, the destination may accept new writes.
        switched = true;
        let sync = app.capture(AGENT, &[], "")?.trim() == "yes";
        let plan = app.capture_plan("", sync, token, &to)?;
        let hash = plan
            .lines()
            .find_map(|line| line.strip_prefix("plan "))
            .ok_or("Invalid Compose plan")?;
        app.capture_plan(hash, sync, token, &to)?;
        app.execute(END, &[], "")?;
        Ok(())
    })();

    if let Err(error) = result {
        if switched {
            return Err(format!("{error}; target data is retained and the source stays read-only. Complete the deployment before resuming the project timer.").into());
        }
        let recovered = (|| -> Result<(), Error> {
            if frozen {
                database_step(config, path, &source, binding, token, THAW)?;
            }
            if stopped {
                network::private_up(&previous, host, path)?;
                app.execute(COMPOSE_ACTION, &["resume"], &from)?;
            }
            app.execute(END, &[], "")
        })();
        return match recovered {
            Ok(()) => Err(format!("{error}; original application configuration is active").into()),
            Err(recovery) => Err(format!(
                "{error}; recovery failed: {recovery}. Migration state remains on {host}."
            )
            .into()),
        };
    }
    println!(
        "Migrated {} from {} to {}",
        binding.name, source.id, target.id
    );
    Ok(())
}

fn database_step(
    config: &StarryConfig,
    path: &Path,
    instance: &starry_core::postgres::Instance,
    binding: &DatabaseBinding,
    token: &str,
    script: &str,
) -> Result<(), Error> {
    let mut command = database_command(
        config,
        path,
        instance,
        script,
        &[&binding.name, &binding.user, token],
    )?;
    docker::apply(&mut command, "")
}

struct App<'a> {
    config: &'a StarryConfig,
    path: &'a Path,
    host: &'a str,
    project: &'a str,
    service: &'a str,
}

impl App<'_> {
    fn remote(&self, script: &str, extra: &[&str]) -> Result<docker::SshCommand, Error> {
        let mut args = vec![self.project, self.service];
        args.extend_from_slice(extra);
        let mut command = docker::ssh(&self.config.hosts[self.host], self.path)?;
        command.arg(docker::privileged_script(script, &args));
        Ok(command)
    }

    fn capture(&self, script: &str, extra: &[&str], input: &str) -> Result<String, Error> {
        output(&mut self.remote(script, extra)?, input)
    }

    fn execute(&self, script: &str, extra: &[&str], input: &str) -> Result<(), Error> {
        let mut command = self.remote(script, extra)?;
        docker::apply(&mut command, input)
    }

    fn capture_plan(
        &self,
        token: &str,
        sync: bool,
        migration: &str,
        input: &str,
    ) -> Result<String, Error> {
        let mut command = docker::ssh(&self.config.hosts[self.host], self.path)?;
        command.arg(docker::plan_command(
            self.project,
            token,
            None,
            sync,
            migration,
        )?);
        output(&mut command, input)
    }
}

fn output(command: &mut docker::SshCommand, input: &str) -> Result<String, Error> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(input.as_bytes());
    let result = child.wait_with_output()?;
    written?;
    if !result.status.success() {
        return Err(format!("Remote migration command exited with {}", result.status).into());
    }
    Ok(String::from_utf8(result.stdout)?)
}

const PLAN: &str = r#"
set -eu
observed=$(docker ps -a --filter "label=com.docker.compose.project=$1" \
    --filter "label=com.docker.compose.service=$2" --format "{{.ID}} {{.State}}")
test -n "$observed" || { echo "No existing Compose service to migrate" >&2; exit 1; }
{ printf "%s\n" "$1" "$2" "$observed"; cat; } | sha256sum | cut -d " " -f 1
"#;

const BEGIN: &str = r#"
set -eu
umask 022
registry=/var/lib/starry/adopted-$1
install -d -m 755 "$registry"
exec 8<"$registry"
flock -w 60 8
for item in "$registry/"*; do
    [ ! -f "$item" ] || { echo "Replace adopted services before migrating the database" >&2; exit 1; }
done
unit=starry-docker-$1
state=/var/lib/starry/migrations/$1
install -d -m 755 /var/lib/starry/migrations
if [ -f "/etc/starry/$1/compose.yaml" ]; then
    [ -d /run/systemd/system ] && [ -f "/etc/starry/$1/reconcile-lock" ] || {
        echo "Migration requires a compatible systemd Compose agent" >&2
        exit 1
    }
fi
mkdir -m 755 "$state" || { echo "A migration for this Compose project already exists" >&2; exit 1; }
printf "%s\n" "$3" > "$state/plan"
exec 8<&-
if [ -d /run/systemd/system ] && systemctl is-active --quiet "$unit.timer"; then
    touch "$state/resume-timer"
    if ! systemctl stop "$unit.timer" || ! systemctl start "$unit.service"; then
        if systemctl start "$unit.timer"; then
            rm -f -- "$state/plan" "$state/resume-timer"
            rmdir -- "$state"
        fi
        echo "Could not pause the Compose agent for migration" >&2
        exit 1
    fi
fi
"#;

const COMPOSE_ACTION: &str = r#"
set -eu
manifest=$(mktemp)
trap 'rm -f -- "$manifest"' EXIT
cat > "$manifest"
if [ "$3" = stop ]; then
    docker compose --project-directory "$PWD" --project-name "$1" -f "$manifest" stop "$2"
else
    docker compose --project-directory "$PWD" --project-name "$1" -f "$manifest" up --detach --wait --wait-timeout 60 "$2"
fi
"#;

const FREEZE: &str = r#"
directory="/var/lib/starry/postgres/$container/migrations"
install -d -m 700 "$directory"
state="$directory/$1"
[ ! -e "$state" ] || { echo "The source database already has a migration record" >&2; exit 1; }
admin -d postgres -v "db=$1" -v "login=$2" <<'SQL'
SELECT NOT EXISTS (
    SELECT FROM pg_roles
    WHERE rolcanlogin AND NOT rolsuper AND rolname <> :'login'
      AND rolname !~ '^starry_read_[a-f0-9]{24}$'
      AND has_database_privilege(oid, :'db', 'CONNECT')
) AS exclusive \gset
\if :exclusive
\else
\echo Another login still has access to the source database. Stop external writers before moving it.
SELECT 1 / 0;
\endif
SELECT rolcanlogin AS enabled FROM pg_roles WHERE rolname = :'login' \gset
\if :enabled
\else
\echo Source role is already disabled
SELECT 1 / 0;
\endif
SQL
umask 077
printf "%s\n" "$3" > "$state"
admin -d postgres -v "db=$1" -v "login=$2" <<'SQL'
ALTER ROLE :"login" NOLOGIN;
SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity WHERE datname = :'db';
SELECT count(*) = 0 AS idle FROM pg_stat_activity WHERE datname = :'db' \gset
\if :idle
\else
\echo Source database still has active sessions
SELECT 1 / 0;
\endif
SQL
"#;

const THAW: &str = r#"
state="/var/lib/starry/postgres/$container/migrations/$1"
[ -f "$state" ] && [ "$(cat "$state")" = "$3" ] || exit 0
admin -d postgres -v "login=$2" <<'SQL'
ALTER ROLE :"login" LOGIN;
SQL
rm -f -- "$state"
"#;

const VERIFY: &str = r#"
admin -d "$1" -v "login=$2" <<'SQL'
SET ROLE :"login";
SELECT current_database(), current_user;
SQL
"#;

const AGENT: &str = r#"
if [ -f "/etc/starry/$1/compose.yaml" ]; then echo yes; else echo no; fi
"#;

const SWITCH: &str = r#"
set -eu
touch "/var/lib/starry/migrations/$1/switching"
"#;

const END: &str = r#"
set -eu
state=/var/lib/starry/migrations/$1
if [ -f "$state/resume-timer" ]; then
    systemctl start "starry-docker-$1.timer"
fi
rm -f -- "$state/plan" "$state/switching" "$state/resume-timer"
rmdir -- "$state"
"#;
