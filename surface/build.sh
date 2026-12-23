#!/usr/bin/env bash
# Reproduce the standalone Linux build without changing the installed launcher.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-build}" in
    build|configure) ;;
    *) echo "Usage: bash surface/build.sh [build|configure]" >&2; exit 2 ;;
esac

# Cargo needs the Rust constants that Meson usually generates for us.
python3 -B - <<'PY'
import json
import re
import tomllib
from pathlib import Path

ui = Path("crates/rnote-ui/src")
target = ui / "config.rs"
meson = Path("meson.build").read_text(encoding="utf-8")
package = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]
values = {k.upper(): v for k, v in re.findall(r"^(app_\w+) = '([^']+)'$", meson, re.M)}
values.update(
    APP_NAME_CAPITALIZED="Rnote · Labortest",
    APP_ID="com.github.flxzt.rnote",
    APP_IDPATH="/com/github/flxzt/rnote/",
    APP_VERSION=package["version"],
    APP_VERSION_SUFFIX="-labortest",
    APP_AUTHORS=Path("AUTHORS").read_text(encoding="utf-8").strip(),
    PROFILE="default",
    GETTEXT_PACKAGE="rnote",
    DATADIR="/usr/share",
    LOCALEDIR="/usr/share/locale",
    LIBDIR="/usr/lib",
)
template = (ui / "config.rs.in").read_text(encoding="utf-8")
content = re.sub(r"@(\w+)@", lambda m: json.dumps(values[m[1]], ensure_ascii=False), template)
if target.is_symlink() or (target.exists() and target.read_text(encoding="utf-8") != content):
    raise SystemExit(f"Another configuration exists at {target}. Use a fresh checkout.")
if not target.exists():
    target.write_text(content, encoding="utf-8")
PY
if [[ "${1:-build}" == configure ]]; then exit 0; fi

export CARGO_TARGET_DIR="$PWD/target"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_OPT_LEVEL=0
export CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false CARGO_PROFILE_DEV_OVERFLOW_CHECKS=false
export CARGO_INCREMENTAL=0 RUSTFLAGS='-C link-arg=-fuse-ld=lld'
nice -n 15 cargo build --locked -j2 -p rnote \
    --config 'profile.dev.package.rnote-engine.opt-level=1' \
    --config 'profile.dev.package.rnote-compose.opt-level=1' \
    --config 'profile.dev.package.rnote.opt-level=1'

mkdir -p surface/out
install -s -m 755 target/debug/rnote surface/out/Rnote-Labortest
echo "Built surface/out/Rnote-Labortest"
