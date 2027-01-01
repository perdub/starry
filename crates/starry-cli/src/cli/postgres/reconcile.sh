database=$1 login=$2
shift 2
IFS= read -r password
test -n "$password"
reader="starry_read_$(printf "%s" "$database" | sha256sum | cut -c 1-24)"
for extension do
    available=$(admin -d postgres -At -v "extension=$extension" <<'SQL'
SELECT EXISTS (SELECT FROM pg_available_extensions WHERE name = :'extension');
SQL
)
    if [ "$available" != t ]; then
        printf 'PostgreSQL extension %s is unavailable in the selected image\n' "$extension" >&2
        exit 1
    fi
done
admin -d postgres -v "db=$database" -v "login=$login" -v "reader=$reader" <<'SQL'
SELECT format('CREATE ROLE %I LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'login')
  WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = :'login') \gexec
SELECT format('CREATE DATABASE %I OWNER %I ALLOW_CONNECTIONS false', :'db', :'login')
  WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'db') \gexec
SELECT pg_get_userbyid(datdba) = :'login' AS owned FROM pg_database WHERE datname = :'db' \gset
\if :owned
\else
\echo Database is owned by a different role
SELECT 1 / 0;
\endif
REVOKE CONNECT ON DATABASE postgres, template1 FROM PUBLIC;
REVOKE CONNECT ON DATABASE :"db" FROM PUBLIC;
SELECT format('CREATE ROLE %I LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'reader')
  WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = :'reader') \gexec
ALTER ROLE :"reader" SET default_transaction_read_only = on;
GRANT pg_read_all_data TO :"reader";
GRANT CONNECT ON DATABASE :"db" TO :"reader";
ALTER DATABASE :"db" ALLOW_CONNECTIONS true;
SQL
{ printf '%s\n' "$password" "$password"; } |
    admin -d postgres -c "\\password $login"
for extension do
    admin -d "$database" -v "extension=$extension" <<'SQL'
CREATE EXTENSION IF NOT EXISTS :"extension";
SQL
done
