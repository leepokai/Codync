set -e
git fetch -q --depth 1 origin a3044fbfc3d78ca917f5e5d61fdd4131ea844e36; git checkout -q FETCH_HEAD -- host
(cd host && rustup toolchain install && cargo build --release --bin codync-host); cp "host/target/release/codync-host$EXE" "before$EXE"
git config core.autocrlf false; git apply --ignore-whitespace bench/fix.patch
(cd host && cargo build --release --bin codync-host); cp "host/target/release/codync-host$EXE" "after$EXE"
for s in "717 200" "2000 400"; do set -- $s; mkdir -p g; cp bench/base.db g/codync.db; python3 bench/gen.py g $1 $2 0; mv g/codync.db s$1.db; done
ls -la ./*.db; df -h .
