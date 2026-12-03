#!/usr/bin/env python3
"""OCR accuracy measure (#221): runs LimarePDF's OCR over scans and scores the text it adds
against the true text, read back with Poppler's pdftotext, as other apps read it, or with
`--reader limarepdf` by LimarePDF's own `text`, as its search and copying read it. The method
behind the "Accuracy and speed" table in docs/scanning-and-ocr.md; testing.md's "Scanning and
OCR" record says what ran.

A manifest (TOML) lists the cases, with paths relative to it:

    [[case]]
    name = "sheet, phone"
    input = "phone/sheet.pdf"              # a PDF, or a picture (JPEG, PNG, TIFF)
    truth = ["page-1.txt", "page-2.txt"]   # the true text of each page in `pages`
    pages = [1, 2]                         # optional: 1, 2, ... one per truth file
    words_only = false                     # optional: truth in no known order, words found only
    lang = "deu"                           # optional: Tesseract's language, eng by default
    ocr_lang = "greek"                     # optional: LimarePDF's `ocr --lang`, latin by default

tools/ocr-sheet/ holds a two-page test sheet with the true text of each page (page-1.txt, page-2.txt):
print sheet.pdf, scan or photograph it, and list the scans with that truth. sheet.pdf is made from
sheet.fodt with `soffice --headless --convert-to pdf --outdir tools/ocr-sheet tools/ocr-sheet/sheet.fodt`.
tools/ocr-sheet/patterns.py makes a set of the sheet printed over security backgrounds, with its
manifest (#322).

Each case is measured as it is and after optimize-scans, the guide's order. The OCR skips a PDF
that already carries text (phone scanner apps add their own), so that text is scored as "own
text" and the PDF is rebuilt from its pictures first.

Scores, per page:
  CER       edit distance over the true text's length, after NFC, ligatures expanded, line-end
            hyphens joined, spaces collapsed and direction marks dropped, and with curly quotes
            and guillemets as straight quotes and … as three dots, as LimarePDF writes them
  CER(f)    the same with accents and typographic signs folded to ASCII: what's misread beyond
            accents and signs such as curly quotes (signs with no ASCII form still count)
  words     the share of the true words found, in any order, ignoring case; (f) folded
  junk      the words read beyond the true ones, as a share of the true words, ignoring case and
            folded: a pattern read as text shows here (a misread word counts here as well as
            among the words not found)
  s/page    the OCR command's time over its pages, start-up included
Chinese and Japanese, written without spaces, are scored by character (#228): spaces are left out
of both texts, "words" are the characters found, and (f) also folds full-width letters, digits and
signs to their usual forms (NFKC). Korean, Greek, Cyrillic and Arabic are scored by words, as Latin
is, a word's marks (Arabic vowel signs, harakat) part of it, and folded away in (f). Right-to-left
text is scored in reading order, as pdftotext gives it, without the direction marks it puts around
each run (U+202A..U+202E), which no one sees. Languages read with a language file (Korean, Cyrillic,
Greek, Arabic) need it added, or --language-folder naming a folder that holds it
(crates/limarepdf-core/tools/fetch-ocr-languages.sh fetches them).
With --tesseract, Tesseract reads the same pages rendered as the OCR renders them, in the case's
language, its models from --tessdata DIR if given. A page whose pictures are marked at a lower
resolution than they have (phone scans often say 72 dpi) is rendered larger than its pixels, which
hurts Tesseract more than LimarePDF; the measure notes it, and `images --dpi` with the true
resolution makes a fairer reference.

    python3 -I tools/ocr-accuracy.py MANIFEST --work DIR [--cli PATH] [--tesseract] [--tessdata DIR]
                                     [--reader poppler|limarepdf] [--language-folder DIR] [--json OUT]
    python3 -I tools/ocr-accuracy.py --self-test
"""
import argparse
import collections
import dataclasses
import json
import pathlib
import random
import re
import shutil
import subprocess
import sys
import time
import tomllib
import unicodedata

CLI = pathlib.Path(__file__).resolve().parent.parent / "target" / "release" / "limarepdf-cli"
OCR_DPI, MAX_SIDE = 300, 7000  # as limarepdf-core's ocr.rs renders a page
LIGATURES = str.maketrans({"ﬀ": "ff", "ﬁ": "fi", "ﬂ": "fl", "ﬃ": "ffi", "ﬄ": "ffl", "ﬅ": "st", "ﬆ": "st"})
# Marks LimarePDF writes in their plain form, by choice (#348): a straight quote stands for the
# curly one or the guillemet, three dots for the ellipsis.
PLAIN_MARKS = str.maketrans(dict.fromkeys("‘’‚‛‹›", "'") | dict.fromkeys("“”„‟«»", '"') | {"…": "..."})
FOLD = str.maketrans(
    {"ł": "l", "Ł": "L", "ø": "o", "Ø": "O", "đ": "d", "Đ": "D", "ı": "i", "ß": "ss", "ẞ": "SS"}
    | {"œ": "oe", "Œ": "OE", "æ": "ae", "Æ": "AE", "…": "..."}
    | dict.fromkeys("‘’‚‛′‹›", "'")
    | dict.fromkeys("“”„‟″«»", '"')
    | dict.fromkeys("‐‑‒–—―−", "-")
)
OCR_LANGS = ("latin", "chinese", "japanese", "korean", "cyrillic", "greek", "arabic")  # `ocr --lang`
UNSPACED = ("chinese", "japanese")  # written without spaces: scored by character
# A word: letters and digits with the marks on them, which `\w` alone doesn't take (a word with
# a vowel sign inside, as حوَّل, would be two).
MARKS = "".join(chr(c) for c in range(0x300, 0x10000) if unicodedata.category(chr(c)).startswith("M"))
WORD = re.compile(f"\\w[\\w{MARKS}]*")
# The marks that set the direction of text without showing (bidi controls): pdftotext puts them
# around each run of right-to-left text and of numbers in it.
DIRECTION_MARKS = dict.fromkeys([0x61C, 0x200E, 0x200F, *range(0x202A, 0x202F), *range(0x2066, 0x206A)])


@dataclasses.dataclass
class Case:
    name: str
    input: pathlib.Path
    pages: list
    truth: list
    words_only: bool = False
    lang: str = "eng"
    ocr_lang: str = "latin"


def levenshtein(a, b):
    """The edit distance between `a` and `b` (Myers' bit-parallel method, in Hyyrö's form)."""
    if not a:
        return len(b)
    peq = {}
    for i, c in enumerate(a):
        peq[c] = peq.get(c, 0) | 1 << i
    mask, top = (1 << len(a)) - 1, 1 << (len(a) - 1)
    pv, mv, d = mask, 0, len(a)
    for c in b:
        eq = peq.get(c, 0)
        xv = eq | mv
        xh = (((eq & pv) + pv) ^ pv) | eq
        ph = mv | (~(xh | pv) & mask)
        mh = pv & xh
        if ph & top:
            d += 1
        elif mh & top:
            d -= 1
        ph = (ph << 1 | 1) & mask
        mh = (mh << 1) & mask
        pv = mh | (~(xv | ph) & mask)
        mv = ph & xv
    return d


def normalise(text):
    """`text` in NFC, ligatures expanded, line-end hyphens joined, spaces collapsed, direction
    marks dropped, marks in their plain form."""
    text = unicodedata.normalize("NFC", text).translate(LIGATURES).translate(DIRECTION_MARKS).translate(PLAIN_MARKS)
    text = re.sub(r"(\w)-[ \t]*\n\s*(?=\w)", r"\1", text)
    return " ".join(text.split())


def fold(text, width=False):
    """`text` with accents and typographic signs folded to ASCII; `width`, for Chinese and
    Japanese, with full-width forms folded (NFKC) instead of accents: their marks, as in が, are
    part of the letter."""
    if width:
        return " ".join(unicodedata.normalize("NFKC", text).translate(FOLD).split())
    text = unicodedata.normalize("NFD", text.translate(FOLD))
    text = "".join(c for c in text if not unicodedata.combining(c))
    return " ".join(unicodedata.normalize("NFC", text).split())


def cer(truth, read):
    return levenshtein(truth, read) / max(len(truth), 1)


def compared(truth, read, unspaced):
    """The true and read texts normalised, then folded; `unspaced`, Chinese or Japanese, without
    their spaces."""
    nt, nr = normalise(truth), normalise(read)
    ft, fr = fold(nt, unspaced), fold(nr, unspaced)
    if unspaced:
        return tuple(s.replace(" ", "") for s in (nt, nr, ft, fr))
    return nt, nr, ft, fr


def words(text, by_char=False):
    """`text`'s words, ignoring case; `by_char`, its letters and digits each."""
    return collections.Counter(re.findall(r"\w", text.casefold()) if by_char else WORD.findall(text.casefold()))


def words_found(truth, read, by_char=False):
    """The share of `truth`'s words that `read` has, in any order, ignoring case."""
    t, r = words(truth, by_char), words(read, by_char)
    return sum((t & r).values()) / max(sum(t.values()), 1)


def junk(truth, read, by_char=False):
    """The words `read` has beyond `truth`'s, as a share of `truth`'s words, ignoring case."""
    t, r = words(truth, by_char), words(read, by_char)
    return sum((r - t).values()) / max(sum(t.values()), 1)


def parse_cases(data, base):
    cases = []
    for c in data.get("case", []):
        name = c.get("name", "?")
        unknown = set(c) - {"name", "input", "truth", "pages", "words_only", "lang", "ocr_lang"}
        if unknown:
            raise ValueError(f"{name}: unknown keys {sorted(unknown)}")
        ocr_lang = c.get("ocr_lang", "latin")
        if ocr_lang not in OCR_LANGS:
            raise ValueError(f"{name}: ocr_lang {ocr_lang!r} isn't one of {', '.join(OCR_LANGS)}")
        truth = [base / t for t in c["truth"]]
        pages = c.get("pages", list(range(1, len(truth) + 1)))
        if len(pages) != len(truth):
            raise ValueError(f"{name}: {len(pages)} pages but {len(truth)} truth files")
        lang = c.get("lang", "eng")
        if not re.fullmatch(r"[a-z_]+(\+[a-z_]+)*", lang):
            raise ValueError(f"{name}: lang {lang!r} isn't a Tesseract language like deu or fra+eng")
        cases.append(Case(name, base / c["input"], pages, truth, c.get("words_only", False), lang, ocr_lang))
    if not cases:
        raise ValueError("no [[case]] in the manifest")
    return cases


def run(*args):
    """The command's output; its error message if it fails."""
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True, errors="replace")
    if r.returncode:
        raise RuntimeError(f"{pathlib.Path(str(args[0])).name} {args[1]}: {(r.stderr or r.stdout).strip()}")
    return r.stdout


def page_text(pdf, page):
    return run("pdftotext", "-enc", "UTF-8", "-f", page, "-l", page, pdf, "-")


def read_back(cli, pdf, page, reader):
    """The page's text as `reader` reads it: Poppler's pdftotext, or LimarePDF's `text`."""
    if reader == "poppler":
        return page_text(pdf, page)
    out = run(cli, "text", "--pages", page, pdf)
    return out.split("\n", 1)[1] if out.startswith("--- page") else out


def page_size(pdf, page):
    m = re.search(r"size:\s+([\d.]+) x ([\d.]+) pts", run("pdfinfo", "-f", page, "-l", page, pdf))
    return float(m.group(1)), float(m.group(2))


def render_dpi(w, h):
    """The dpi the OCR renders a `w` × `h` pt page at."""
    return min(OCR_DPI, MAX_SIDE * 72 / max(w, h))


def picture_ppi(pdf, page):
    """The resolution the page's largest picture is marked at; None if it has none."""
    pictures = [ln.split() for ln in run("pdfimages", "-f", page, "-l", page, "-list", pdf).splitlines()[2:]]
    pictures = [p for p in pictures if len(p) > 13 and p[2] == "image"]
    if not pictures:
        return None
    return float(max(pictures, key=lambda p: int(p[3]) * int(p[4]))[12])


def upscale_note(page, ppi, w, h):
    """A note when the page's pictures are rendered over 1.5 times larger than their pixels."""
    k = render_dpi(w, h) / ppi if ppi else 0
    if k <= 1.5:
        return None
    return (
        f"page {page}: pictures marked {ppi:.0f} dpi, so read at {k:.1f} times their pixels, which"
        " hurts Tesseract; `images --dpi` at their true resolution makes a fairer reference"
    )


def rebuild(cli, pdf, d, notes):
    """`pdf` without its text: its pictures saved and made into pages again, at their own dpi."""
    pictures = [ln.split() for ln in run("pdfimages", "-list", pdf).splitlines()[2:]]
    pictures = [p for p in pictures if len(p) > 13 and p[2] == "image"]
    per_page = collections.Counter(int(p[0]) for p in pictures)
    if any(n > 1 for n in per_page.values()) or len(per_page) != int(
        re.search(r"^Pages:\s+(\d+)", run("pdfinfo", pdf), re.M).group(1)
    ):
        raise RuntimeError("not one picture a page, so it can't be rebuilt")
    dpis = {(p[12], p[13]) for p in pictures}
    if len(dpis) > 1:
        notes.append(f"pictures at {len(dpis)} resolutions: rebuilt at the first page's")
    saved = d / "pictures"
    run(cli, "save-images", "--out-dir", saved, pdf)
    out = d / "image-only.pdf"
    run(cli, "images", "-o", out, "--dpi", pictures[0][12], *sorted(saved.iterdir()))
    return out


def tesseract_read(pdf, page, d, lang, tessdata):
    dpi = render_dpi(*page_size(pdf, page))
    png = d / f"tesseract-page-{page}"
    run("pdftoppm", "-r", f"{dpi:.2f}", "-f", page, "-l", page, "-gray", "-png", "-singlefile", pdf, png)
    models = ["--tessdata-dir", tessdata] if tessdata else []
    return run("tesseract", png.with_suffix(".png"), "-", *models, "-l", lang)


def score(case, label, read, secs):
    rows, unspaced = [], case.ocr_lang in UNSPACED
    for page, text, truth in zip(case.pages, read, case.truth):
        nt, nr, ft, fr = compared(truth.read_text(encoding="utf-8"), text, unspaced)
        rows.append(
            {
                "case": case.name,
                "variant": label,
                "page": page,
                "cer": None if case.words_only else cer(nt, nr),
                "cer_folded": None if case.words_only else cer(ft, fr),
                "words": words_found(nt, nr, unspaced),
                "words_folded": words_found(ft, fr, unspaced),
                "junk": junk(ft, fr, unspaced),
                "seconds": secs,
            }
        )
    return rows


def measure(case, cli, work, tesseract, tessdata, reader, folder):
    """The case's score rows and notes; its outputs and read text left in a folder of `work`."""
    d = work / (re.sub(r"\W+", "-", case.name.lower()).strip("-") or "case")
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    rows, notes, pdf = [], [], case.input
    if pdf.suffix.lower() != ".pdf":
        run(cli, "images", "-o", d / "input.pdf", pdf)
        pdf = d / "input.pdf"
    own = [page_text(pdf, p) for p in case.pages]
    if any(t.strip() for t in own):
        notes.append("already carries text, which the OCR skips: that text scored, then rebuilt")
        rows += score(case, "own text", own, None)
        pdf = rebuild(cli, pdf, d, notes)
    for p in case.pages:
        note = upscale_note(p, picture_ppi(pdf, p), *page_size(pdf, p))
        if note:
            notes.append(note)
    pages = ",".join(map(str, case.pages))
    run(cli, "optimize-scans", "-o", d / "optimized.pdf", pdf, "--pages", pages)
    for label, src in (("as is", pdf), ("optimized", d / "optimized.pdf")):
        stem = label.replace(" ", "-")
        start = time.perf_counter()
        lang = ["--lang", case.ocr_lang] + (["--language-folder", folder] if folder else [])
        log = run(cli, "ocr", "-o", d / f"{stem}-ocr.pdf", src, "--pages", pages, *lang)
        secs = (time.perf_counter() - start) / len(case.pages)
        notes += [f"{label}: {ln}" for ln in log.splitlines() if "skipped" in ln]
        read = [read_back(cli, d / f"{stem}-ocr.pdf", p, reader) for p in case.pages]
        for p, text in zip(case.pages, read):
            (d / f"{stem}-page-{p}.txt").write_text(text, encoding="utf-8")
        rows += score(case, label, read, secs)
    if tesseract:
        start = time.perf_counter()
        read = [tesseract_read(pdf, p, d, case.lang, tessdata) for p in case.pages]
        rows += score(case, "Tesseract", read, (time.perf_counter() - start) / len(case.pages))
    return rows, notes


def report(results):
    pct = lambda x: "     -" if x is None else f"{x * 100:5.1f}%"
    print(
        f"{'case':<28} {'variant':<10} {'page':>4} {'CER':>6} {'CER(f)':>6} {'words':>6} {'(f)':>6} {'junk':>6}"
        f" {'s/page':>6}"
    )
    for r in (r for res in results for r in res["rows"]):
        secs = "     -" if r["seconds"] is None else f"{r['seconds']:6.2f}"
        print(
            f"{r['case'][:28]:<28} {r['variant']:<10} {r['page']:>4} {pct(r['cer'])} "
            f"{pct(r['cer_folded'])} {pct(r['words'])} {pct(r['words_folded'])} {pct(r['junk'])} {secs}"
        )
    for res in results:
        for n in res["notes"]:
            print(f"{res['case']}: {n}")


def slow_levenshtein(a, b):
    row = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        prev, row[0] = row[0], i
        for j, cb in enumerate(b, 1):
            prev, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, prev + (ca != cb))
    return row[-1]


def self_test():
    failures, checks = [], 0

    def check(what, got, want):
        nonlocal checks
        checks += 1
        if got != want:
            failures.append(f"{what}: expected {want!r}, got {got!r}")

    rng = random.Random(221)
    for _ in range(300):
        a, b = ("".join(rng.choice("abé ") for _ in range(rng.randrange(150))) for _ in "ab")
        check(f"levenshtein({a!r}, {b!r})", levenshtein(a, b), slow_levenshtein(a, b))
    check("kitten, sitting", levenshtein("kitten", "sitting"), 3)
    check("to empty", levenshtein("abc", ""), 3)
    check("plain marks", normalise("« l’ete » „ja“ – “ok”…"), "\" l'ete \" \"ja\" – \"ok\"...")
    check("normalise", normalise("ﬁne  été collec-\n  ted A-12\f"), "fine été collected A-12")
    check(
        "fold",
        fold("Zażółć gęślą jaźń. Größe, cœur « oui » – “ok” …"),
        'Zazolc gesla jazn. Grosse, coeur " oui " - "ok" ...',
    )
    check("words found", words_found("the cat the dog", "The dog, cat!"), 0.75)
    check("junk", junk("the cat the dog", "The dog, cat! VOID void"), 0.5)
    check("no junk", junk("the cat the dog", "the dog"), 0.0)
    check("a misread word is junk", junk("the cat", "the cot"), 0.5)
    check("cer", cer("abcd", "abed"), 0.25)
    check(
        "Japanese without spaces, full-width folded",
        compared("日本語の テスト、\nＡ１が", "日本語のテスト、A1が", True),
        ("日本語のテスト、Ａ１が", "日本語のテスト、A1が", "日本語のテスト、A1が", "日本語のテスト、A1が"),
    )
    check("Greek accents folded", compared("Τρίτη", "Τριτη", False)[2:], ("Τριτη", "Τριτη"))
    check("a word with harakat inside", words("حوَّل نائباً، 25"), collections.Counter(["حوَّل", "نائباً", "25"]))
    check("harakat folded", compared("حوَّل", "حول", False)[2:], ("حول", "حول"))
    check("direction marks dropped", normalise("‫الفصل ‪1‬‬"), "الفصل 1")
    check("characters found", words_found("中文字。", "中文", True), 2 / 3)
    check("characters as junk", junk("中文", "中文字字", True), 1.0)
    check("render dpi, letter", render_dpi(612, 792), 300)
    check("render dpi, a 29 x 37 in phone scan", round(render_dpi(29 * 72, 37 * 72), 1), 189.2)
    check("no note at the pictures' own size", upscale_note(1, 300, 612, 792), None)
    check("no note without pictures", upscale_note(1, None, 612, 792), None)
    check("note when upscaled", "2.6 times" in (upscale_note(2, 72, 29 * 72, 37 * 72) or ""), True)
    toml = '[[case]]\nname = "a"\ninput = "x.pdf"\ntruth = ["1.txt", "2.txt"]\n'
    cases = parse_cases(tomllib.loads(toml), pathlib.Path("/m"))
    check("default pages", cases[0].pages, [1, 2])
    check("default lang", cases[0].lang, "eng")
    check("default ocr_lang", cases[0].ocr_lang, "latin")
    for ocr_lang in ("korean", "arabic"):
        given = toml + f'ocr_lang = "{ocr_lang}"\n'
        check("ocr_lang", parse_cases(tomllib.loads(given), pathlib.Path("/m"))[0].ocr_lang, ocr_lang)
    check("lang", parse_cases(tomllib.loads(toml + 'lang = "fra+eng"\n'), pathlib.Path("/m"))[0].lang, "fra+eng")
    check("relative paths", (cases[0].input, cases[0].truth[1]), (pathlib.Path("/m/x.pdf"), pathlib.Path("/m/2.txt")))
    for bad, why in (
        (toml + "pages = [2]\n", "1 pages but 2"),
        (toml + "dpi = 3\n", "unknown keys"),
        (toml + 'lang = "-l x"\n', "isn't a Tesseract language"),
        (toml + 'ocr_lang = "hebrew"\n', "isn't one of latin"),
        ("", "no [[case]]"),
    ):
        try:
            parse_cases(tomllib.loads(bad), pathlib.Path("/m"))
            check(f"refuses {why}", "accepted", why)
        except ValueError as e:
            check(f"refuses {why}", why in str(e), True)
    for f in failures:
        print(f"self-test: {f}")
    print(f"self-test: {checks} checks, {len(failures)} failed")
    return not failures


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        sys.exit(0 if self_test() else 1)
    ap = argparse.ArgumentParser(description="OCR accuracy measure; see the file's docstring.")
    ap.add_argument("manifest", type=pathlib.Path)
    ap.add_argument("--work", type=pathlib.Path, required=True, help="where outputs and read text go")
    ap.add_argument("--cli", type=pathlib.Path, default=CLI)
    ap.add_argument("--tesseract", action="store_true")
    ap.add_argument("--tessdata", type=pathlib.Path, help="Tesseract's models (*.traineddata), if not its own")
    ap.add_argument("--reader", choices=["poppler", "limarepdf"], default="poppler", help="what reads the text back")
    ap.add_argument("--language-folder", type=pathlib.Path, help="the OCR's language files, if not those added")
    ap.add_argument("--json", type=pathlib.Path, help="the scores and notes as JSON")
    args = ap.parse_args()
    manifest = args.manifest.resolve()
    tessdata = args.tessdata and args.tessdata.resolve()
    folder = args.language_folder and args.language_folder.resolve()
    results, failed = [], 0
    for case in parse_cases(tomllib.loads(manifest.read_text(encoding="utf-8")), manifest.parent):
        try:
            work = args.work.resolve()
            rows, notes = measure(case, args.cli, work, args.tesseract, tessdata, args.reader, folder)
        except (RuntimeError, OSError) as e:
            rows, notes, failed = [], [f"failed: {e}"], failed + 1
        results.append({"case": case.name, "rows": rows, "notes": notes})
    report(results)
    if args.json:
        args.json.write_text(json.dumps(results, indent=1, ensure_ascii=False), encoding="utf-8")
    print(f"{len(results)} cases, {failed} failed")
    sys.exit(1 if failed else 0)
