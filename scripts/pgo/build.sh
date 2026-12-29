#!/bin/sh
# Train a native release build on generated or user-supplied lean4export files.
set -eu

policy=--axiom-policy=exclude-native-marked
case ${1-} in
    --axiom-policy=allow-all-declared-axioms|--axiom-policy=exclude-native-marked)
        policy=$1
        shift
        ;;
esac
synthetic=false
if [ "${1-}" = "--synthetic" ]; then
    synthetic=true
    shift
    if [ "$#" -ne 0 ]; then
        echo "--synthetic takes no export paths." >&2
        exit 2
    fi
elif [ "$#" -eq 0 ]; then
    echo "Usage: $0 [--axiom-policy=POLICY] (--synthetic | export.ndjson ...)" >&2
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
cpu_flags="-Ctarget-cpu=native"
build() {
    CARGO_ENCODED_RUSTFLAGS="${cpu_flags}${separator}$1" \
        cargo build --release --locked --target "$host" --target-dir "$work" \
            --features "${KEFIR_PGO_FEATURES:-}"
}

if [ "$synthetic" = true ]; then
    export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO-fat}"
    python3 "$(dirname "$0")/workload.py" "$work/training.ndjson" "$work/invalid.ndjson" 2048 "$work/arithmetic.ndjson"
    set -- "$work/training.ndjson" "$work/invalid.ndjson" "$work/arithmetic.ndjson"
fi

# Train the inline and pooled paths with the same inputs.
build "-Cprofile-generate${separator}-Cllvm-args=--instrprof-atomic-counter-update-all"
checker=$work/$host/release/kefir
for input do
    # Upstream's 10:1 balance keeps wide arithmetic visible without making
    # it the dominant workload. User-supplied files retain equal weights.
    weight=1
    if [ "$synthetic" = true ] && [ "$input" != "$work/arithmetic.ndjson" ]; then
        weight=10
    fi
    status=0
    IN="$input" LLVM_PROFILE_FILE="$work/$weight-single-%m.profraw" "$checker" "$policy" --proof-threads=1 >/dev/null || status=$?
    parallel_status=0
    IN="$input" LLVM_PROFILE_FILE="$work/$weight-worker-%m.profraw" \
        "$checker" "$policy" >/dev/null || parallel_status=$?
    if [ "$parallel_status" -ne "$status" ]; then
        echo "Training exit codes differ on $input ($status and $parallel_status)." >&2
        exit 1
    fi
    if [ "$synthetic" = true ]; then
        case "$input:$status" in
            "$work/training.ndjson:0"|"$work/arithmetic.ndjson:0"|"$work/invalid.ndjson:1") ;;
            *) echo "Unexpected generated training result for $input (exit $status)." >&2; exit 1 ;;
        esac
    fi
    case $status in
        0|1|2) echo "Trained on $input (exit $status)." >&2 ;;
        *) echo "Training stopped on $input (exit $status)." >&2; exit "$status" ;;
    esac
done
set --
for raw in "$work"/*.profraw; do
    name=${raw##*/}
    set -- "$@" "--weighted-input=${name%%-*},$raw"
done
"$profdata" merge -o "$work/merged.profdata" "$@"
build "-Cprofile-use=$work/merged.profdata"
# The acceptance runner needs these digests before the private build
# directory disappears. Leave ordinary builds and user inputs alone.
if [ "$synthetic" = true ] && [ "${KEFIR_PGO_RECEIPT:-}" = 1 ]; then
    (cd "$work" && sha256sum training.ndjson invalid.ndjson arithmetic.ndjson merged.profdata) > "$out/training.sha256"
fi
mv "$checker" "$out/kefir"
echo "$out/kefir"
