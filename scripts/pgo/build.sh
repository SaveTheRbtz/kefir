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
workers=${KEFIR_PGO_PROOF_THREADS:-auto}
case $workers in
    auto) ;;
    ''|0*|*[!0-9]*) echo "KEFIR_PGO_PROOF_THREADS must be auto or a positive integer." >&2; exit 2 ;;
    *) ;;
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
cpu_flags="-Ctarget-cpu=${KEFIR_PGO_TARGET_CPU:-native}"
if [ -n "${KEFIR_PGO_TUNE_CPU:-}" ]; then
    cpu_flags="${cpu_flags}${separator}-Ztune-cpu=$KEFIR_PGO_TUNE_CPU"
fi
build() {
    CARGO_ENCODED_RUSTFLAGS="${cpu_flags}${separator}$1" \
        cargo build --release --locked --target "$host" --target-dir "$work" \
            --features "${KEFIR_PGO_FEATURES:-}"
}

if [ "$synthetic" = true ]; then
    export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO-fat}"
    rounds=900
    if [ "$workers" != 1 ]; then
        # Generate enough declarations and bytes to exercise the worker path.
        rounds=2048
    fi
    python3 "$(dirname "$0")/workload.py" "$work/training.ndjson" "$work/invalid.ndjson" "$rounds"
    set -- "$work/training.ndjson" "$work/invalid.ndjson"
fi

instrument=-Cprofile-generate
if [ "$workers" != 1 ]; then
    instrument="$instrument${separator}-Cllvm-args=--instrprof-atomic-counter-update-all"
fi
build "$instrument"
checker=$work/$host/release/kefir
for input do
    status=0
    IN="$input" LLVM_PROFILE_FILE="$work/%m.profraw" "$checker" "$policy" --proof-threads=1 >/dev/null || status=$?
    if [ "$workers" != 1 ]; then
        parallel_status=0
        if [ "$workers" = auto ]; then
            worker_option=--single-pass
        else
            worker_option=--proof-threads=$workers
        fi
        IN="$input" LLVM_PROFILE_FILE="$work/worker-%m.profraw" \
            "$checker" "$policy" "$worker_option" >/dev/null || parallel_status=$?
        if [ "$parallel_status" -ne "$status" ]; then
            echo "Training exit codes differ on $input ($status and $parallel_status)." >&2
            exit 1
        fi
    fi
    if [ "$synthetic" = true ]; then
        case "$input:$status" in
            "$work/training.ndjson:0"|"$work/invalid.ndjson:1") ;;
            *) echo "Unexpected generated training result for $input (exit $status)." >&2; exit 1 ;;
        esac
    fi
    case $status in
        0|1|2) echo "Trained on $input (exit $status)." >&2 ;;
        *) echo "Training stopped on $input (exit $status)." >&2; exit "$status" ;;
    esac
done
"$profdata" merge -o "$work/merged.profdata" "$work"/*.profraw
build "-Cprofile-use=$work/merged.profdata"
# The acceptance runner needs these digests before the private build
# directory disappears. Leave ordinary builds and user inputs alone.
if [ "$synthetic" = true ] && [ "${KEFIR_PGO_RECEIPT:-}" = 1 ]; then
    (cd "$work" && sha256sum training.ndjson invalid.ndjson merged.profdata) > "$out/training.sha256"
fi
mv "$checker" "$out/kefir"
echo "$out/kefir"
