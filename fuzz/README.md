# Fuzzing

Fuzz targets for LimarePDF's readers (REL-12), run with [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
and libFuzzer. This folder is a workspace of its own: nothing here is built by the main workspace or a release. CI
checks that the targets still build and that `Cargo.lock` here passes `cargo deny` (`.github/workflows/ci.yml`), and
`.github/workflows/fuzz.yml` runs each target for five minutes every week. libFuzzer is C++, used only here, for
development.

| Target | What it fuzzes |
| --- | --- |
| `open` | Any bytes opened as a PDF (`Pdf::from_bytes`, repair included), and a document that opens saved again |
| `content` | A page's content stream, read for its text, editable objects and paragraphs. After a line `%LimarePDF private`, the rest is the page's private data for LimarePDF (`/PieceInfo /LimarePDF /Private`, the page then US Letter): the paragraphs' frames and their indents and spacing (#241), by which the page's paragraphs are found, read and their settings taken; the first is written again with more space after it and 1.5 lines apart, and the page's paragraphs found again. Before that, a copy of the page is resized onto A5 sideways (#248), scaled to fit inside margins or kept at its size as the input's length says, and read again with its guides. Core's paragraph and resize tests seed it (`seeds::content`, `seeds::seed`) |
| `draw` | The same, drawn as the app draws a page, on a 200-point page so the picture stays small |
| `redact` | A page's content stream on that page, redacted: the text of every built-in pattern found to be marked (#254), then those areas and one over the page's middle redacted with one of three looks (#253), black with fitted text, clear with small text repeated, or red with large Times bold on the right; at once or as marks applied, as Apply redactions does; the input's length picks which, and the page is read again after. Core's redaction and redaction look tests seed it (`seeds::seed`) |
| `readers` | Any bytes opened as a PDF, then its annotations (the first four file attachments' files read, the first comment given a status and a tick on a copy, and the first polygon or polyline given a point more, a new look and a turn on a copy, its points drawn as a new cloud there too; on copies, the first rectangle or ellipse turned, then resized along its own sides and turned to a quarter turn, the first text box turned a quarter, and when it is a callout its box moved, its point and knee moved and its arrowhead switched, and a new callout drawn on the first page; on another, the first page's first four comments moved together, then removed together with their replies), form fields, the fields worked out from others (the first one read changed on a copy, the rest worked out after it), buttons' actions (the first four pressed on a copy, and their label and actions changed and written back on another), the first text field given a format, the sum of another field and a range on a copy, bookmarks and first pages' text read, and a form made for Adobe Reader alone, its answers |
| `form_detect` | Any bytes opened as a PDF, its first page's blanks found (#234), fields made on them and the form read back |
| `form_data` | Any bytes read as a form data file (FDF or XFDF) and as a sheet (CSV, tab-delimited text); what reads as a data file is written in every format and read again, the FDF with the same values, and a sheet read is written and read back the same |
| `form_scripts` | Any text read as a text field's format, keystroke, validate and calculate scripts (#232), split at zero bytes, then values shown, typed and kept with them; what a value kept becomes is taken again as it is; the calculation worked out twice, alike, with the values as the form's fields (`name=text`); each standard setting the scripts stand for written as LimarePDF makes it and read back the same, and the calculate part read as a formula in simplified field notation, written and read back the same |
| `xfa` | Any text read as a hybrid form's XFA part (#236), split at zero bytes: its template and data packets, then values. The form made of them has a field for each field the template names, filled with the values in turn, each written into the data as the app writes it; data a fill changed reads as XML, an XFA part taken away stays away, and the form, reset, saved and opened again, keeps its XFA part or not as it was. Its buttons are push buttons, each pressed: at most one action from its XFA click script, a reset written into the data the same way; and the template's text is read as a click script too. The same packets first make a form made for Adobe Reader alone, the first value as what Adobe Reader saved of its state (the `form` packet): its answers are read, at most the 10,000 listed, each name once |
| `xmp` | Any bytes as a document's XMP metadata (#255), beside document information of its own, and as a metadata template: the document's metadata read, changed as the app changes it (the title, a custom property, the first field that can be changed, a field added), saved and read again. It must show the change; a packet that could be read still can, with the field added in it, and a template made of the document reads back. Core's metadata tests seed it |
| `patterns` | Any bytes as patterns and the text they are looked for in (#254): the first byte picks the built-in kinds (phone numbers, email addresses, card numbers, dates, identity numbers) and whether the bytes up to the first zero byte are a shape or a regular expression of your own as well, and whether the matches are looked for in the text's middle only, as a page's are with the next page's start after it; the rest is the text. Every match must lie in the text, start where it was looked for and follow the one before without overlapping it. Core's pattern tests seed it |
| `merge` | Any bytes opened as a PDF, its pages added to a form with a field of each kind (Acrobat's names, `Text1`…), and that form's pages added to it; each document made has its fields read and is saved |
| `images` | Any bytes imported as a picture page (PNG, JPEG, TIFF) |
| `verify` | Any bytes opened as a PDF and its signatures checked as the app checks them, then against a trust list of the test certificates |
| `signature` | Any bytes as a signature's `/Contents`, in a one-page PDF signed over the rest; the first byte picks the `/SubFilter` (CMS, a timestamp token, or PKCS#1 beside a test certificate) |
| `sign` | Any bytes signed as a PDF with the RSA test ID, as the app signs one (#251); the first byte picks the password it is read with (none, or the open or permissions password core's signing tests protect their seeds with), a new box or its first signature field, whether it is certified, and whether a comment is added before signing. Signed, it must open with the same password, and a comment is saved after the signature |
| `trustfiles` | Any text read as a trust list (`trust.txt`), saved and read again: the same certificates trusted, in the same roles |
| `pkcs12` | Any bytes read as a digital ID file (PKCS#12), with the test IDs' passwords; the first byte picks one |
| `ipp` | Any bytes read as the printing service's answer (IPP), and its paper sizes and margins as printing reads them |
| `timestamp_reply` | Any bytes read as a timestamp server's answer, as signing reads it (#249): an 8-byte nonce, the signature value asked for (its length in 2 bytes, then the value) and the answer. That is read as HTTP (by its length, in chunks or to the end), its reply and the token it grants checked against the value and nonce; then as a bare reply and as a bare token, so that what changes inside them isn't first refused for HTTP's lengths. Core's timestamp tests seed it with what the stand-in timestamp server answered them |
| `revocation` | Any bytes read as an answer saying whether a certificate was withdrawn, as checking signatures reads one (#252): a certificate and its issuer's (each its length in 2 bytes, then the certificate), then the answer. That is read as an OCSP answer, as a certificate revocation list, as a signature's revocation information and as Acrobat's archive attribute, and checked for the certificate at 2026-06-01 12:00, with and without a trusted timestamp giving that time. Core's revocation tests seed it with the stand-in authorities' answers |
| `add_validation` | Any bytes given long-term validation as LimarePDF adds it (#252), the first byte picking the password it is read with (none, `open` or `owner`). Every certificate its signatures and validation information carry is trusted, nothing is asked online and no timestamp is had: what the document holds is gathered into its validation information (`/DSS`, with a `/VRI` entry for each signature), written in a revision of its own and checked as it is before it is handed out. Adding again to what was written must find nothing to add. Core's long-term validation tests seed it with their documents, before and after |

`pkcs12`, `ipp`, `timestamp_reply`, `revocation`, `add_validation`, `form_scripts` and `xfa` reach core's readers through `fuzz_seam`
(core's `lib.rs`; `sign` opens its test ID with it, `fuzz_seam::unlocked_id`),
built only with `--cfg fuzzing`, as `cargo fuzz` builds; never in the app. Under it a digital ID's key derivation
stops at 10,000 iterations (the test IDs take 6,144 at most), so each run stays short; the integrity check is never
skipped, so the fuzzer reaches what lies past it through the test IDs as they are. Under it too, `form_detect` draws
the page in at most 200,000 pixels to look for its blanks, not 8 million (`MOST_PIXELS` in `form_detect.rs`), the
way a page 40 times the size is drawn: libFuzzer follows every comparison the pixels go through, so a page drawn as
usual takes seconds, and this one about a fifth of a second.

## Running

Once, install a nightly toolchain and cargo-fuzz:

```
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz --locked
```

From the repository, seed the corpus from the repository's own test files (made-up documents, the signature
samples, test certificates and digital IDs, and a few content streams and printing-service answers; `seed.sh` needs
Python 3) and the inputs the audit's regression tests build, then run a target for a few minutes under a memory
limit:

```
sh fuzz/seed.sh
cargo +nightly fuzz run open -- -max_total_time=300 -rss_limit_mb=2048 -timeout=20 -max_len=262144
```

For those inputs `seed.sh` runs core's tests that build them (O-04) with `LIMAREPDF_FUZZ_SEEDS` naming the corpus
folder: each writes what it built into the folders of the targets that read it (`<test>-<digest>`), as
`crates/limarepdf-core/tests/common/seeds.rs` says. Without the variable they write nothing. An input over
`-max_len` is left out (the M-01 documents, about 370 KiB). A test added for a finding whose input a target reads
keeps it the same way: a call to `common::seeds`, and its test file in `seed.sh`'s list. If those tests fail, or
don't build, `seed.sh` warns (an annotation in GitHub Actions) and goes on: the seeds already written are kept,
and fuzzing runs with them and the rest. The test run reports the failure.

`cargo +nightly fuzz list` lists the targets. A failure is saved in `fuzz/artifacts/<target>/`; run it again with
`cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`, and shrink it with `cargo +nightly fuzz tmin`.
The corpus and the artifacts are git-ignored: a failure found becomes a test in the crate it concerns, written to
fail first, as any bug's does, and the input itself is never committed unless it is made up. Problems in hayro or
lopdf are recorded in the backlog (PB items), as other upstream problems are.

CI's `fuzz` workflow (`.github/workflows/fuzz.yml`) runs every target for five minutes with these limits, weekly and
by hand from the Actions tab. It is never a required check: a failure is looked at, its input is kept as the run's
artifact, and it becomes a test as above. Recorded runs are in [testing.md](../docs/developer/testing.md#automated-tests).
