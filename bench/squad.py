"""Builds the benchmark: 490 Wikipedia articles as text files, and 1,190 questions people wrote
about them, in English and in professional Turkish translation (SQuAD 1.1 and XQuAD).

    python3 bench/squad.py OUT_FOLDER

Writes OUT/wiki/*.txt and OUT/en.tsv, OUT/tr.tsv (file, byte offset of the answer, question).
"""

import json
import re
import sys
import urllib.request
from pathlib import Path

SQUAD = "https://rajpurkar.github.io/SQuAD-explorer/dataset/"
XQUAD = "https://raw.githubusercontent.com/google-deepmind/xquad/master/"


def get(out, url):
    to = out / "download" / url.rsplit("/", 1)[1]
    to.parent.mkdir(parents=True, exist_ok=True)
    if not to.exists():
        urllib.request.urlretrieve(url, to)
    return json.loads(to.read_text("utf-8"))["data"]


def main():
    out = Path(sys.argv[1])
    wiki = out / "wiki"
    wiki.mkdir(parents=True, exist_ok=True)
    where = {}
    for name in ("train-v1.1.json", "dev-v1.1.json"):
        for article in get(out, SQUAD + name):
            title = re.sub(r"[^\w.-]+", "_", article["title"])
            text, at = [], 0
            for p in article["paragraphs"]:
                for q in p["qas"]:
                    answer = q["answers"][0]["answer_start"]
                    where[q["id"]] = (f"{title}.txt", at + len(p["context"][:answer].encode()))
                text.append(p["context"])
                at += len(p["context"].encode()) + 2
            (wiki / f"{title}.txt").write_bytes("\n\n".join(text).encode())
    for lang in ("en", "tr"):
        rows = []
        for article in get(out, f"{XQUAD}xquad.{lang}.json"):
            for p in article["paragraphs"]:
                for q in p["qas"]:
                    file, at = where[q["id"]]
                    rows.append(f"{file}\t{at}\t{' '.join(q['question'].split())}\n")
        (out / f"{lang}.tsv").write_text("".join(rows), "utf-8")
        print(lang, len(rows), "questions")


main()
