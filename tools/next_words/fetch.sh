#!/bin/sh
# Download the text the lists of next words are made from into DIR.
#
# Usage: tools/next_words/fetch.sh DIR
#
# Tatoeba's export changes every week, so its files won't match SHA256SUMS for
# long: the ones data/*.bin came from are kept with the project's archive of
# this work (see README.md). A newer export works too, and gives slightly
# different lists.
#
# Licences: Tatoeba CC BY 2.0 FR (https://tatoeba.org/en/downloads), OASST1
# Apache 2.0 (https://huggingface.co/datasets/OpenAssistant/oasst1), Common
# Voice's English sentences CC0 (server/data/en/LICENSE in
# https://github.com/common-voice/common-voice), MASSIVE, for measuring only,
# CC BY 4.0 (https://github.com/alexa/massive).
set -eu
sums=$(cd "$(dirname "$0")" && pwd)/SHA256SUMS
mkdir -p "$1"
cd "$1"
# Not half a file under its own name.
get() { [ -f "$1" ] || { curl -fsSL --retry 3 -o "$1.part" "$2" && mv "$1.part" "$1"; }; }
get eng_sentences.tsv.bz2 https://downloads.tatoeba.org/exports/per_language/eng/eng_sentences.tsv.bz2
get ita_sentences.tsv.bz2 https://downloads.tatoeba.org/exports/per_language/ita/ita_sentences.tsv.bz2
get oasst1.jsonl.gz https://huggingface.co/datasets/OpenAssistant/oasst1/resolve/fdf72ae0827c1cda404aff25b6603abec9e3399b/2023-04-12_oasst_ready.messages.jsonl.gz
get massive.tar.gz https://amazon-massive-nlu-dataset.s3.amazonaws.com/amazon-massive-dataset-1.1.tar.gz
get cv.en.txt https://raw.githubusercontent.com/common-voice/common-voice/12b7bd6df9ee52b594464b0d6664742619d91df1/server/data/en/sentence-collector.txt
sha256sum -c "$sums"
