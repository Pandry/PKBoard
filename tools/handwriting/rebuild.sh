#!/bin/bash
# Rebuild data/handwriting.bin from nothing, and measure it.
#
# Usage: tools/handwriting/rebuild.sh FOLDER [--quick]
#
# Everything goes to FOLDER, which is created, and nothing into the repository:
# the last lines say what to copy. --quick trains for a few minutes only. That
# proves that every step works, not that the result reads well. What is there
# already is used again, so a run that was stopped goes on.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
folder=${1:?which folder? See the top of this file}
steps=40000 more=10000 lines=14000 whole=12000 last=10000 count=800 most=() run=full
if [ "${2:-}" = --quick ]; then
    steps=300 more=100 lines=100 whole=100 last=100 count=100 most=(--most 50) run=quick
fi
mkdir -p "$folder"
folder=$(cd "$folder" && pwd)
export PYTHONDONTWRITEBYTECODE=1
python=${PYTHON:-python3}

if [ ! -e "$folder/python" ]; then
    if command -v uv >/dev/null; then
        uv venv --quiet --python "$python" "$folder/python.new"
        uv pip install --quiet --python "$folder/python.new/bin/python" --index-strategy unsafe-best-match -r "$here/requirements.txt"
    else
        "$python" -m venv "$folder/python.new"
        "$folder/python.new/bin/python" -m pip install --quiet -r "$here/requirements.txt"
    fi
    mv "$folder/python.new" "$folder/python"
fi
python="$folder/python/bin/python"

"$python" "$here/fetch.py" "$folder"

# train NAME ARGUMENT...: go on with it if it was stopped.
train() {
    local out=$folder/$1 resume=()
    if [ -e "$out/checkpoint.pt" ]; then resume=(--resume); fi
    "$python" "$here/train.py" "$folder" "$out" "${@:2}" "${resume[@]}"
}
train "$run" --steps "$steps" --most-words 1
# Then slowly once more: signs next to words are small, and learned late.
train "$run-more" --start "$folder/$run/weights.pt" --steps "$more" --rate 1e-3 --seed 2 --most-words 1
# Whole lines, with their spaces, only once it can read words.
train "$run-lines" --start "$folder/$run-more/weights.pt" --steps "$lines" --batch 32 --rate 1.5e-3 --seed 3
# Lines are mostly put together from pieces: more words as people wrote them.
train "$run-whole" --start "$folder/$run-lines/weights.pt" --steps "$whole" --batch 32 --rate 8e-4 --seed 4 --whole 0.5
train "$run-last" --start "$folder/$run-whole/weights.pt" --steps "$last" --batch 32 --rate 7e-4 --seed 5 --whole 0.5
# Most of that, but not all: it forgets a little of what it knew.
"$python" "$here/mix.py" "$folder/$run-whole/weights.pt" "$folder/$run-last/weights.pt" 0.7 "$folder/$run-mixed"

"$python" "$here/samples.py" "$folder" --count "$count"
"$python" "$here/measure.py" "$folder/sets" '*-test' --model "$folder/$run-mixed/model.bin" "${most[@]}" | tee "$folder/$run-mixed/figures.txt"
sha256sum "$folder/$run-mixed/model.bin" "$here/../../data/handwriting.bin"
echo "To use it: cp $folder/$run-mixed/model.bin $here/../../data/handwriting.bin, and run cargo test"
