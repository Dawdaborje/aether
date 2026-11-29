#!/usr/bin/env bash
# Times the export writers at growing row counts; prints format,rows,millis,bytes,max_rss_kb.
# Run from anywhere: bash facets/report/examples/export_bench.sh
set -euo pipefail
cd "$(dirname "$0")/../../.."
cargo build --quiet --release -p aether_report --example export_bench
bin=target/release/examples/export_bench
rss=$(mktemp)
trap 'rm -f "$rss"' EXIT

# Runs "$@" and writes its peak memory in KB to $rss: GNU time when installed, else Python's getrusage.
peak() {
    if [ -x /usr/bin/time ]; then
        /usr/bin/time -f "%M" -o "$rss" "$@"
    else
        python3 -c 'import resource, subprocess, sys
subprocess.run(sys.argv[2:], check=True)
open(sys.argv[1], "w").write(str(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss))' "$rss" "$@"
    fi
}

echo "format,rows,millis,bytes,max_rss_kb"
for format in xlsx csv csv.gz; do
    for rows in 10000 50000 100000 250000 500000 1000000 2000000 5000000; do
        [ "$format" = xlsx ] && [ "$rows" -gt 1048575 ] && continue
        line=$(peak "$bin" "$format" "$rows")
        echo "$line,$(tr -d '\n' < "$rss")"
    done
done
