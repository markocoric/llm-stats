#!/bin/sh
set -eu

# Docker Compose mounts the Argon2 hash as a secret. Always prefer it so a
# stale/escaped value in .env cannot break or override the Compose deployment.
if [ -f /run/secrets/admin_password_hash ]; then
    ADMIN_PASSWORD_HASH="$(tr -d '\r\n' < /run/secrets/admin_password_hash)"
    export ADMIN_PASSWORD_HASH
fi

exec "$@"
