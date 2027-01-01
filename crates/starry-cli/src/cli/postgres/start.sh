set -eu
umask 077
name=$1 image=$2 address=$3 dns=$4
directory=/var/lib/starry/postgres/$name
install -d -m 700 "$directory"
exec 9>"$directory/lock"
flock -w 30 9
if [ ! -s "$directory/ca.crt" ]; then
    cd "$directory"
    openssl req -new -x509 -newkey rsa:3072 -nodes -days 3650 \
        -subj "/CN=$name CA" -keyout ca.key -out ca.crt.tmp
    openssl req -new -newkey rsa:3072 -nodes -subj "/CN=$dns" -keyout server.key -out server.csr
    printf 'subjectAltName=DNS:db,DNS:database,DNS:%s\nextendedKeyUsage=serverAuth\n' "$dns" > server.ext
    openssl x509 -req -in server.csr -CA ca.crt.tmp -CAkey ca.key -set_serial 1 -days 825 \
        -extfile server.ext -out server.crt
    openssl rand -hex 32 > password
    mv -f ca.crt.tmp ca.crt
fi

if docker container inspect "$name" >/dev/null 2>&1; then
    settings=$(docker container inspect --format '{{index .Config.Labels "starry.postgres"}} {{.Config.Image}} {{with index .NetworkSettings.Networks "starry-private"}}{{.IPAMConfig.IPv6Address}}{{end}}' "$name")
    [ "$settings" = "true $image $address" ] || {
        echo "Existing PostgreSQL container has a different owner, image, or address" >&2
        exit 1
    }
    docker start "$name" >/dev/null
else
    cat > "$directory/start" <<'EOF'
#!/bin/sh
set -eu
install -d -m 700 -o postgres -g postgres /run/starry-pg
for file in server.key server.crt password; do
    install -m 600 -o postgres -g postgres "/starry-source/$file" "/run/starry-pg/$file"
done
cat > /run/starry-pg/pg_hba.conf <<'HBA'
local   all   postgres          peer
local   all   /^starry_read_    peer map=starry
local   all   all               scram-sha-256
hostssl all   all      ::/0     scram-sha-256
HBA
printf '%s\n' 'starry postgres /^starry_read_[a-f0-9]{24}$' > /run/starry-pg/pg_ident.conf
chown postgres:postgres /run/starry-pg/pg_hba.conf /run/starry-pg/pg_ident.conf
export POSTGRES_PASSWORD_FILE=/run/starry-pg/password
exec docker-entrypoint.sh postgres -c listen_addresses=:: -c ssl=on \
    -c ssl_cert_file=/run/starry-pg/server.crt -c ssl_key_file=/run/starry-pg/server.key \
    -c hba_file=/run/starry-pg/pg_hba.conf -c ident_file=/run/starry-pg/pg_ident.conf
EOF
    docker volume create --label starry.postgres=true "$name" >/dev/null
    [ "$(docker volume inspect --format '{{index .Labels "starry.postgres"}}' "$name")" = true ] || {
        echo "Existing PostgreSQL data volume is unmanaged" >&2
        exit 1
    }
    docker run --detach --name "$name" --label starry.postgres=true --restart unless-stopped \
        --network starry-private --ip6 "$address" \
        --mount "type=volume,src=$name,dst=/var/lib/starry-pgdata" \
        --mount "type=bind,src=$directory/start,dst=/starry-source/start,readonly" \
        --mount "type=bind,src=$directory/password,dst=/starry-source/password,readonly" \
        --mount "type=bind,src=$directory/server.key,dst=/starry-source/server.key,readonly" \
        --mount "type=bind,src=$directory/server.crt,dst=/starry-source/server.crt,readonly" \
        -e PGDATA=/var/lib/starry-pgdata/pgdata --entrypoint /bin/sh "$image" /starry-source/start >/dev/null
fi
for attempt in $(seq 1 60); do
    if [ "$(docker exec -u postgres "$name" psql -X -Atqc 'SHOW listen_addresses' 2>/dev/null)" = "::" ]; then
        exit 0
    fi
    sleep 1
done
echo "PostgreSQL did not become ready" >&2
exit 1
