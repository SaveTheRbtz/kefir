#!/bin/sh
# Train a native release build on the supplied lean4export files.
set -eu

policy=--axiom-policy=exclude-native-marked
case ${1-} in
    --axiom-policy=allow-all-declared-axioms|--axiom-policy=exclude-native-marked)
        policy=$1
        shift
        ;;
esac
if [ "$#" -eq 0 ]; then
    echo "Usage: $0 [--axiom-policy=POLICY] export.ndjson ..." >&2
    exit 2
fi
for input do
    if [ ! -r "$input" ]; then
        echo "Cannot read training input: $input" >&2
        exit 1
    fi
done

host=$(rustc --print host-tuple)
profdata="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata"
if [ ! -x "$profdata" ]; then
    echo "Install llvm-profdata with 'rustup component add llvm-tools-preview'." >&2
    exit 1
fi
out=${CARGO_TARGET_DIR:-target}/pgo
mkdir -p "$out"
out=$(cd "$out" && pwd -P)
work=$(mktemp -d "$out/.build.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

# Encoded flags preserve spaces in the profile path. An explicit host target
# applies instrumentation to the checker and its dependencies only.
separator=$(printf '\037')
build() {
    CARGO_ENCODED_RUSTFLAGS="-Ctarget-cpu=native${separator}$1" \
        cargo build --release --locked --target "$host" --target-dir "$work"
}

build -Cprofile-generate
checker=$work/$host/release/kefir
for input do
    status=0
    IN="$input" LLVM_PROFILE_FILE="$work/%m.profraw" "$checker" "$policy" >/dev/null || status=$?
    case $status in
        0|1|2) echo "Trained on $input (exit $status)." >&2 ;;
        *) echo "Training stopped on $input (exit $status)." >&2; exit "$status" ;;
    esac
done
"$profdata" merge -o "$work/merged.profdata" "$work"/*.profraw
build "-Cprofile-use=$work/merged.profdata"
mv "$checker" "$out/kefir"
echo "$out/kefir"
