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
steps=40000 more=10000 count=800 most=() run=full
if [ "${2:-}" = --quick ]; then
    steps=300 more=100 count=100 most=(--most 50) run=quick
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
resume=()
if [ -e "$folder/$run/checkpoint.pt" ]; then resume=(--resume); fi
"$python" "$here/train.py" "$folder" "$folder/$run" --steps "$steps" "${resume[@]}"
# Then slowly once more: signs next to words are small, and learned late.
resume=()
if [ -e "$folder/$run-more/checkpoint.pt" ]; then resume=(--resume); fi
"$python" "$here/train.py" "$folder" "$folder/$run-more" --start "$folder/$run/weights.pt" --steps "$more" --rate 1e-3 --seed 2 "${resume[@]}"
"$python" "$here/samples.py" "$folder" --count "$count"
"$python" "$here/measure.py" "$folder/sets" '*-test' --model "$folder/$run-more/model.bin" "${most[@]}" | tee "$folder/$run-more/figures.txt"
sha256sum "$folder/$run-more/model.bin" "$here/../../data/handwriting.bin"
echo "To use it: cp $folder/$run-more/model.bin $here/../../data/handwriting.bin, and run cargo test"
