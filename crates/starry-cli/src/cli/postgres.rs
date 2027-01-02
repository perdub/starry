use std::path::{Path, PathBuf};
use std::process::Stdio;

use clap::{Args, Subcommand};
use serde_yaml_ng::{Mapping, Value};
use starry_core::{StarryConfig, load_tree, postgres::Instance};

use super::{CliContext, docker};

mod migration;

type Error = Box<dyn std::error::Error>;

#[derive(Debug, Args)]
pub struct PostgresArgs {
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Create or reconcile the PostgreSQL instance and its declared databases
    Up { instance: String },
    /// Export a managed database to a new local archive
    Export {
        instance: String,
        database: String,
        archive: PathBuf,
    },
    /// Restore a local database archive into an empty managed database
    Restore {
        instance: String,
        database: String,
        archive: PathBuf,
    },
    /// Preview or confirm moving a managed database to the instance declared in YAML
    Migrate {
        service: String,
        #[arg(long)]
        from: String,
        #[arg(long, default_value = "starry")]
        project: String,
        #[arg(long)]
        expect_plan: Option<String>,
    },
    /// Open a read-only psql session over SSH
    Connect {
        instance: String,
        database: String,
        #[arg(short, long)]
        command: Option<String>,
    },
}

pub fn run(args: PostgresArgs, ctx: &CliContext) -> Result<(), Error> {
    let path = &ctx.config_dir;
    let config = StarryConfig::from_value(&load_tree(path)?)?;
    let bindings = config.postgres_bindings()?;
    match args.action {
        Action::Up { instance } => {
            let selected: Vec<_> = bindings
                .iter()
                .filter(|(_, _, _, entry)| entry.id == instance)
                .collect();
            let instance = &selected
                .first()
                .ok_or("Unknown or unused PostgreSQL instance")?
                .3;
            start(&config, path, instance)?;
            let mut seen = std::collections::BTreeSet::new();
            for (_, _, binding, _) in selected {
                if seen.insert(&binding.name) {
                    reconcile(&config, path, instance, binding)?;
                }
            }
        }
        Action::Export {
            instance,
            database,
            archive,
        } => {
            let (_, _, _, instance) = bindings
                .iter()
                .find(|(_, _, b, entry)| entry.id == instance && b.name == database)
                .ok_or("Unknown managed database")?;
            let directory = archive
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut staged = tempfile::NamedTempFile::new_in(directory)?;
            let mut command = database_command(&config, path, instance, EXPORT, &[&database])?;
            let mut child = command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()?;
            let copied =
                std::io::copy(&mut child.stdout.take().expect("piped stdout"), &mut staged);
            if !child.wait()?.success() {
                return Err("PostgreSQL export failed".into());
            }
            copied?;
            staged.as_file_mut().sync_all()?;
            staged.persist_noclobber(archive)?;
        }
        Action::Restore {
            instance,
            database,
            archive,
        } => {
            let (_, _, binding, instance) = bindings
                .iter()
                .find(|(_, _, b, entry)| entry.id == instance && b.name == database)
                .ok_or("Unknown managed database")?;
            let archive = std::fs::File::open(archive)?;
            let mut command = database_command(
                &config,
                path,
                instance,
                RESTORE,
                &[&database, &binding.user],
            )?;
            if !command.stdin(Stdio::from(archive)).status()?.success() {
                return Err("PostgreSQL restore failed".into());
            }
        }
        Action::Migrate {
            service,
            from,
            project,
            expect_plan,
        } => {
            migration::run(
                &config,
                path,
                &service,
                &from,
                &project,
                expect_plan.as_deref(),
            )?;
        }
        Action::Connect {
            instance,
            database,
            command,
        } => {
            let (_, _, _, instance) = bindings
                .iter()
                .find(|(_, _, binding, entry)| entry.id == instance && binding.name == database)
                .ok_or("Unknown managed database")?;
            let container = instance.container();
            let mut args = vec![container.as_str(), database.as_str()];
            let mut ssh = docker::ssh_mode(&config.hosts[&instance.host], path, command.is_none())?;
            if let Some(sql) = &command {
                args.push(sql);
            }
            ssh.arg(docker::privileged_script(CONNECT, &args));
            if !ssh.status()?.success() {
                return Err("PostgreSQL connection ended unsuccessfully".into());
            }
        }
    }
    Ok(())
}

fn start(config: &StarryConfig, path: &Path, instance: &Instance) -> Result<(), Error> {
    let mut command = command(
        config,
        path,
        instance,
        include_str!("postgres/start.sh"),
        &[
            &instance.container(),
            &instance.image,
            &instance.address.to_string(),
            &instance.dns_name(),
        ],
    )?;
    docker::apply(&mut command, "")
}

fn reconcile(
    config: &StarryConfig,
    path: &Path,
    instance: &Instance,
    binding: &starry_core::postgres::DatabaseBinding,
) -> Result<(), Error> {
    let mut arguments = vec![binding.name.as_str(), binding.user.as_str()];
    arguments.extend(binding.extensions());
    let mut command = database_command(
        config,
        path,
        instance,
        include_str!("postgres/reconcile.sh"),
        &arguments,
    )?;
    docker::apply(&mut command, &format!("{}\n", binding.password(config)?))
}

fn provision(
    config: &StarryConfig,
    path: &Path,
    instance: &Instance,
    binding: &starry_core::postgres::DatabaseBinding,
) -> Result<(), Error> {
    start(config, path, instance)?;
    reconcile(config, path, instance, binding)
}

fn command(
    config: &StarryConfig,
    path: &Path,
    instance: &Instance,
    script: &str,
    arguments: &[&str],
) -> Result<docker::SshCommand, Error> {
    let mut command = docker::ssh(&config.hosts[&instance.host], path)?;
    command.arg(docker::privileged_script(script, arguments));
    Ok(command)
}

fn database_command(
    config: &StarryConfig,
    path: &Path,
    instance: &Instance,
    script: &str,
    arguments: &[&str],
) -> Result<docker::SshCommand, Error> {
    let container = instance.container();
    let mut args = vec![container.as_str()];
    args.extend_from_slice(arguments);
    command(
        config,
        path,
        instance,
        &format!("{MANAGED_DATABASE}\n{script}"),
        &args,
    )
}

pub(super) fn runtime_compose(
    config: &StarryConfig,
    host: &str,
    path: &Path,
) -> Result<String, Error> {
    let mut rendered = config.compose_for_runtime(host)?;
    let mut cas = std::collections::BTreeMap::new();
    for (service, placement, _, instance) in config.postgres_bindings()? {
        if host != placement {
            continue;
        }
        let name = format!("starry-ca-{}", instance.id);
        if !cas.contains_key(&name) {
            let mut command = command(
                config,
                path,
                &instance,
                "cat -- /var/lib/starry/postgres/\"$1\"/ca.crt",
                &[&instance.container()],
            )?;
            let result = command.output()?;
            if !result.status.success() {
                return Err(
                    format!("PostgreSQL instance `{}` is not provisioned", instance.id).into(),
                );
            }
            let cert = String::from_utf8(result.stdout)?;
            if !cert.starts_with("-----BEGIN CERTIFICATE-----\n")
                || !cert.trim_end().ends_with("-----END CERTIFICATE-----")
            {
                return Err("Invalid PostgreSQL CA certificate".into());
            }
            cas.insert(name.clone(), cert);
        }
        let spec = rendered["services"][service]
            .as_mapping_mut()
            .ok_or("Missing service")?;
        let entries = spec
            .entry("configs".into())
            .or_insert_with(|| Value::Sequence(Vec::new()));
        entries
            .as_sequence_mut()
            .ok_or("Service configs must be a list")?
            .push(Value::Mapping(Mapping::from_iter([
                ("source".into(), name.into()),
                ("target".into(), starry_core::postgres::CA_PATH.into()),
            ])));
    }
    if !cas.is_empty() {
        let mapping = rendered
            .as_mapping_mut()
            .ok_or("Expected Compose mapping")?;
        let configs = mapping
            .entry("configs".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        let configs = configs
            .as_mapping_mut()
            .ok_or("Expected Compose config mapping")?;
        for (name, cert) in cas {
            if configs.contains_key(&name) {
                return Err(format!("Config name `{name}` belongs to Starry").into());
            }
            configs.insert(
                name.into(),
                Value::Mapping(Mapping::from_iter([("content".into(), cert.into())])),
            );
        }
    }
    Ok(serde_yaml_ng::to_string(&rendered)?)
}

const MANAGED_DATABASE: &str = r#"
set -eu
container=$1
shift
test "$(docker container inspect --format '{{index .Config.Labels "starry.postgres"}}' "$container")" = true
exec 9>"/var/lib/starry/postgres/$container/lock"
flock -w 30 9
admin() { docker exec -u postgres -i "$container" psql -X -v ON_ERROR_STOP=1 "$@"; }
"#;

const EXPORT: &str = r#"
docker exec -u postgres "$container" pg_dump --format=custom --no-owner --no-acl --dbname="$1"
"#;

const CONNECT: &str = r#"
set -eu
test "$(docker container inspect --format '{{index .Config.Labels "starry.postgres"}}' "$1")" = true
reader="starry_read_$(printf "%s" "$2" | sha256sum | cut -c 1-24)"
if [ "$#" -eq 3 ]; then
    exec docker exec -u postgres "$1" psql -X -v ON_ERROR_STOP=1 -U "$reader" -d "$2" -c "$3"
fi
exec docker exec -it -u postgres "$1" psql -X -U "$reader" -d "$2"
"#;

const RESTORE: &str = r#"
database=$1 owner=$2
objects=$(admin -d "$database" -Atqc "SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' AND c.relkind IN ('r','p','S','v','m','f')" </dev/null)
[ "$objects" = 0 ] || { echo "Restore requires an empty database" >&2; exit 1; }
docker exec -u postgres -i "$container" sh -eu -c '
    archive=$(mktemp)
    trap "rm -f -- \"$archive\" \"$archive.list\"" EXIT
    cat > "$archive"
    pg_restore -l "$archive" > "$archive.list"
    sed -i "/ EXTENSION - /d; / COMMENT - EXTENSION /d" "$archive.list"
    pg_restore --single-transaction --exit-on-error --use-list="$archive.list" \
        --no-owner --no-acl --role="$1" --dbname="$2" "$archive"
' -- "$owner" "$database"
"#;
