#!/bin/sh
set -eu
umask 077
dir="$HOME/.config/lightdesk"
mkdir -p "$dir"
if [ ! -e "$dir/db.env" ]; then
  password=$(openssl rand -hex 32)
  (set -C; printf 'LIGHTDESK_DB_PASSWORD=%s\n' "$password" > "$dir/db.env")
fi
docker compose --env-file "$dir/db.env" up -d --wait db
