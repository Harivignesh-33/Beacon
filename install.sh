#!/bin/sh
# Build Beacon 2.0 and install it next to Beacon 1 (does NOT take over Alt+Space).
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release -p beacon
mkdir -p "$HOME/.local/share/beacon2"
install -m 755 target/release/beacon2 "$HOME/.local/share/beacon2/beacon2"
cat > "$HOME/.local/bin/beacon2" <<'SH'
#!/bin/sh
# Fast path: poke the running instance over D-Bus; else start it.
case "${1:---toggle}" in
  --toggle|--show|--hide|--quit)
    act=$(echo "${1:---toggle}" | sed 's/^--//')
    [ $# -le 1 ] && gdbus call --session --dest io.github.beacon2.app --object-path /io/github/beacon2/app \
      --method org.gtk.Actions.Activate "$act" '[]' '{}' >/dev/null 2>&1 && exit 0 ;;
esac
exec "$HOME/.local/share/beacon2/beacon2" "$@"
SH
chmod +x "$HOME/.local/bin/beacon2"
ls -la "$HOME/.local/share/beacon2/beacon2"
echo "Installed. Try:  beacon2 --show"
