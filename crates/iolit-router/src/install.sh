set -eu
# Only a private mktemp directory created by this invocation is removed.
stage=$(mktemp -d /tmp/iolit-wizard.XXXXXX)
trap 'rm -rf "$stage"' EXIT
cat > "$stage/package.tar.gz"
printf '%s  %s\n' "$1" "$stage/package.tar.gz" | sha256sum -c - >/dev/null
cd "$stage"
tar -xzf package.tar.gz
(cd iolit && sha256sum -c SHA256SUMS >/dev/null)
sh iolit/install.sh
/opt/iolit/bin/iolitctl status --json
