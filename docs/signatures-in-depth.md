[User guide](README.md) › Reference

# Digital signatures in depth

The reference for [Digital signatures](signatures.md): how LimarePDF checks signatures and decides whom to trust,
what each result means, which changes after signing are allowed, what signing and saving write, how it works with
other apps, its limits, security notes and troubleshooting. For the everyday tasks (checking a document, trusting a
signer, making a digital ID, signing), start with [Digital signatures](signatures.md).

## Checking a signed PDF

### In the app

Open a signed PDF and LimarePDF checks its signatures in the background; a banner above the pages says "Checking the
digital signatures…" meanwhile, and then gives the result, coloured by the worst signature:

| Colour | Meaning |
| --- | --- |
| Green | Every signature is valid, nothing changed after any of them that the signer didn't allow, you trust every signer and every timestamp authority a signature carries, and there are no warnings. |
| Amber | Nothing is broken and nothing changed that the signers didn't allow, but LimarePDF can't confirm who signed or who gave a timestamp's time (you haven't trusted them), or there are warnings. |
| Grey | LimarePDF can't check a signature (see [Can't check](#what-each-result-means)). |
| Red | A signature is broken, the document was changed after signing in ways the signer didn't allow, or a signer you trust has a certificate that fails a check. |

With one signature the banner gives its result in a sentence, such as "Not changed since Jane Doe signed it. LimarePDF
can't confirm who Jane Doe is."; with several it sums them up. A certified document's banner starts with who
certified it and what the certification allows. The banner's **Signatures** button opens the **Digital signatures** view of
the side panel (also its icon on the left, **Forms and sign > Digital signature > Digital signatures**, or ☰ >
Forms and sign > Digital signature > Digital signatures).

The Digital signatures view lists the signatures in the order they were made. For each: what it is and who made it (click to
go to it on the page), its result in a sentence, the changes made after it (those the signer didn't allow in red;
the first five, all of them in Details), any warnings, and the buttons **Details…** and **Signed version**.
Signature fields nobody has signed yet are listed below the signatures; click one to go to it, and hover to see the
fields signing it would lock. Clicking a signed signature field on the page, with the read tool, opens its details.

**Details** shows everything `limarepdf-cli verify` does (below): the result, trust, who signed and who issued their
certificate, the signing time and where it comes from, any timestamp and its digest, the reason, location and contact
the signer gave (marked as their own words), the algorithm and digest, locked fields, the certificate's serial
number, validity and SHA-256 fingerprint, how much of the file the signature covers, whether each certificate was
withdrawn ([Revocation](#revocation)), every change after signing, warnings, and the certificates the signature
carries. Its buttons trust the signer or an authority (see [Trusting signers](signatures.md#trusting-signers)), ask
the certificates' servers whether any was withdrawn (**Check online**), open the signed version, and go to the
field.

The app checks the **file**: after you change the document, the Digital signatures view says that your unsaved changes
aren't checked. Saving adds your changes after what was signed, so the signatures stay (see
[Saving a signed document](#saving-a-signed-document-in-detail)); LimarePDF then checks the saved file, so the tab shows what other
readers will see in the saved copy, your changes listed under each signature.

### From the command line

```
limarepdf-cli verify contract.pdf
limarepdf-cli verify contract.pdf --json
limarepdf-cli verify locked.pdf --password secret
limarepdf-cli verify contract.pdf --online
```

For each signature it shows the field and page, the result, who signed according to the certificate and who issued
that certificate, when it was signed and where that time comes from, the reason, location and contact the signer
gave, the key and algorithms, fields the signature locked (or *the whole document: no changes allowed afterwards*
for one that locked the document), the certificate's serial number, validity and SHA-256 fingerprint, whether each
certificate of a trusted signer's chain was withdrawn (the Revocation lines, and the timestamp's under its digest:
[Revocation](#revocation)), and any warnings. Signature fields that haven't been signed yet are listed too, with the
fields signing them would lock. When some certificates weren't checked, it ends with the command that asks their
servers: `--online` asks them first ([Asking online](#asking-online)).

When something was added to the file after a signature, it lists the changes under that signature, each marked
allowed or NOT ALLOWED with the reason (see [Changes after signing](#changes-after-signing)).

`limarepdf-cli verify` exits with status 0 when every signature checks as valid (also when there are none) and nothing
changed after any of them that its signer didn't allow, and 1 otherwise, including when a signature can't be
checked or the file can't be opened. `--json` gives the same information for scripts.

### The version that was signed

```
limarepdf-cli verify contract.pdf --signed-version 1 -o as-signed.pdf
```

saves the file exactly as it was when signature 1 (numbered as `limarepdf-cli verify` lists them) was signed, without
anything added later. Open it to see what the signer saw, or compare it with the current file. This is Acrobat's
"View signed version". LimarePDF refuses it for a broken signature, whose "signed version" isn't genuine, and warns when
the signature couldn't be checked.

In the app, **Signed version** in the Digital signatures view (or **View signed version** in Details) opens it in a new tab
named after the document, "(signed version N)", where it is checked like any signed file. Save as to keep it.

The signer's name, reason, location and contact come from the file and are claims by whoever made it; LimarePDF removes
characters that could disguise them (direction changes, invisible characters) before showing them.

## Trusting signers in detail

A valid signature proves the bytes it signed are unchanged since a certain key signed them. Whose key that is, is a
separate question: anyone can make a digital ID with any name on it. LimarePDF answers it from your **trust list**, as
Acrobat does from its trusted certificates. Each valid signature gets a **Trust** line in `limarepdf-cli verify`:

- **trusted: you trust "NAME"**: the signer's own certificate is in your list (**trusted as a signer**). This is
  how you trust someone with a self-made digital ID, such as one made in Acrobat or LimarePDF.
- **trusted: issued under "AUTHORITY", a certificate authority you trust**: the signer's certificate was issued by
  an authority in your list (**trusted as a certificate authority**), directly or through intermediate
  authorities, and every link checks out. The chain is shown, signer first. This is how you trust everyone at an
  organisation whose certificates come from one authority.
- **not confirmed: why**: nothing in your list vouches for the signer. Usual for a self-made ID you haven't
  trusted yet. The reason says what is missing: *a self-made digital ID you haven't trusted*, *issued by "ROOT",
  which you haven't trusted*, or *LimarePDF doesn't have the certificate of "ISSUER"* (the signature doesn't carry the
  whole chain; get the authority's certificate from them).
- **NOT TRUSTED: why**: the certificate is in your list, or leads to an authority there, but fails a check. Take a
  closer look before relying on the signature; see [the reasons](#not-trusted-reasons).

Trust settings affect LimarePDF only: trusting someone in LimarePDF doesn't change Acrobat or any other program, and the
signer's own Acrobat knows nothing about your list.

### Adding and removing trust

The steps in the app are in [Trusting signers](signatures.md#trusting-signers). A change made with
`limarepdf-cli trust` while the app is open counts for documents opened after it.

**From the command line:**

```
limarepdf-cli verify contract.pdf                                   # read the SHA-256 line of signature 1
limarepdf-cli trust add contract.pdf --signature 1                  # trust that signer
limarepdf-cli trust add contract.pdf --signature 1 --authority      # or an authority from that signature's chain
limarepdf-cli trust add contract.pdf --signature 1 --timestamp      # or the authority that timestamped it
limarepdf-cli trust add jane.cer                                    # or a certificate file someone sent you
limarepdf-cli trust add company-ca.cer --authority --label "Our company"
limarepdf-cli trust list
limarepdf-cli trust remove 2                                        # by its number in the list, or its fingerprint
```

**Compare the fingerprint first.** `limarepdf-cli trust add` prints the certificate's SHA-256 fingerprint; check it with the
owner in a way you trust, such as reading it out over the phone. A certificate taken from a signed PDF is only as
trustworthy as that comparison: whoever made the PDF chose the certificate.

`--authority` chooses from the authority certificates the signature and its embedded timestamp carry; when there
are several it lists them and `--pick N` chooses one, as does a certificate file holding several. Trusting an authority trusts every signer it issued a certificate to,
directly or through the intermediate authorities it allowed to issue them; trust the most specific authority that
covers the signers you mean. A certificate you already trust can be added again with the other role to change it.
A certificate authority must say it is one (basic constraints) and be allowed to sign certificates, or LimarePDF refuses
to add it as one. `limarepdf-cli trust add` on a PDF only takes certificates from a valid signature.

The list is `trust.txt` in LimarePDF's settings folder (`$XDG_CONFIG_HOME/limarepdf/` or `~/.config/limarepdf/` on Linux,
`~/Library/Application Support/limarepdf/` on macOS, `%APPDATA%\limarepdf\` on Windows), a text file with each certificate in
PEM form, its label, the date it was added and its fingerprint. The app uses the same list. `--trust-file
FILE` on `limarepdf-cli verify` and `limarepdf-cli trust` uses another list, for example one shared by a team for a script that checks
incoming documents with `limarepdf-cli verify --require-trusted --trust-file team.txt`.

To let others trust **your** signatures, they need your certificate: send them a signed document and let them
compare the fingerprint with you, or export your certificate as a `.cer` file
([Digital IDs](signatures.md#exporting-a-digital-id)). In Acrobat, a recipient trusts you from the signature's
Signature Properties > Show Signer's Certificate, Trust tab, Add to Trusted Certificates (from Adobe's
documentation; not yet tried with a LimarePDF signature).

### What LimarePDF checks before trusting

A trusted signer's own certificate must be usable for signing at the signing time:

- valid at the signing time (see [Signing times](#signing-times); now, when the signature gives no time);
- its key allowed to sign (key usage) and meant for documents: when it limits its uses (extended key usage), they
  must include email protection, code signing, any use, Adobe Authentic Documents, document signing or Microsoft
  document signing (Acrobat's list plus the two document-signing uses: the *document-signing uses* below);
- an RSA key of at least 2048 bits, no repeated extensions, and no critical extension LimarePDF doesn't know.

For a chain to a trusted authority, each certificate on the way must also be signed by the next one's key (checked
over the certificate exactly as written, with matching signature algorithms, and as that key's certificate allows:
see the RSA-PSS rules under [What each result means](#what-each-result-means)), and each issuer must:

- say it is a certificate authority and, if it limits its key's uses, allow signing certificates;
- if it limits the uses of its own certificate (extended key usage), leave a document-signing use open. Each
  certificate from the signer's up to the trusted authority that lists its uses narrows the document-signing uses
  to those it lists, and at least one must be left at the top: an authority listing only web server uses can't
  vouch for a signer meant for documents. A certificate listing *any use*, or no uses, doesn't narrow them. The
  trusted authority is checked too, though you trust it;
- be valid at the signing time;
- allow as many authorities below it as the chain has (path length);
- not sign with SHA-1 or MD5, and have an RSA key of at least 2048 bits;
- not set name constraints, which LimarePDF doesn't check yet (it refuses rather than ignore them).

Certificate policies are processed as RFC 5280 says, with any policy acceptable: when an authority requires an
explicit policy (as qualified-signature authorities in the EU do), some policy must run through every certificate
down to the signer, following policy mappings and any limit on "any policy". LimarePDF follows issuers through the
certificates the signature carries and those in the document's validation data (`/DSS`, added by PAdES tools),
up to ten certificates long. Those certificates only help find the way: trust comes from your list alone. The trust
list's own certificate for an authority is the end of the chain, whatever the document carries under that name.

A **timestamp authority** is judged the same way, for its timestamp: trusted directly or through an authority (the
certificates the timestamp carries help find the way, as a signature's do). Its certificate must meet the profile
RFC 3161 sets for timestamp authorities:

- its extended key usage lists timestamping and nothing else, and is marked critical (the certificate insists on
  it);
- if it limits its key's uses (key usage), they allow signing (digital signature or non-repudiation) and nothing
  more;
- each issuer above it that lists its uses allows timestamping, up to and including the trusted authority.

A timestamp authority whose certificate misses the profile gets a warning saying how, whether you trust it or not,
and isn't trusted.

A document timestamp's Trust line is about its authority. An embedded timestamp shows *(trusted)*, *(LimarePDF can't
confirm this authority, so this time isn't used)* or *(NOT TRUSTED: …; this time isn't used)* on its Timestamp line.
A signature with an embedded timestamp is green only when its timestamp authority is trusted too.

## Revocation

An authority can withdraw (revoke) a certificate before it runs out: when its key was stolen, say, or its holder
left the organization. For every signer and timestamp authority your trust list vouches for, LimarePDF checks each
certificate of the chain but the trusted authority's own, which you vouch for yourself. A signer you trust
directly needs no answer (*not needed: you trust this certificate itself*). Signers you don't trust aren't checked:
their signatures are amber already.

Details has a **Revocation** group for this: the time checked, then a line for each certificate, the signer's first,
and under *The timestamp's authority* the same for an embedded timestamp. `limarepdf-cli verify` prints them on its
Revocation lines, and `--json` gives them as each signature's `revocation`. Each line says one of:

- *not withdrawn when signed*: an answer shows the certificate was good at the time checked, which a trusted
  timestamp gives. Without a trusted timestamp it says *not withdrawn*: good as of when the check was made.
- *withdrawn on DATE (reason), after it was signed*: withdrawn after the time a trusted timestamp gives, so the
  signer stays trusted.
- *withdrawn on DATE (reason)*: withdrawn at or before the time checked, or with no trusted timestamp showing the
  signature came first (a stolen key can claim any time). The signer isn't trusted (Details shows the line in red):
  the Trust line says NOT TRUSTED, *the certificate of "NAME" was withdrawn by its issuer on DATE (reason), before the
  time a trusted timestamp gives*, or *…, and no trusted timestamp shows it was signed before that*.
- *not checked: why*: no answer can be used. Trust stays as it was, so a trusted signer stays trusted.

Each answer is named with who signed it and when it was made, and *fetched online* when it came from a server.

### Where the answers come from

- **The signature itself:** the OCSP answers (RFC 6960) and certificate revocation lists (CRLs, RFC 5280) its CMS
  carries, and those in Acrobat's revocation archive attribute (`adbe-revocationInfoArchival`), which the signer
  signed with it. An embedded timestamp's and a document timestamp's are read too.
- **The document's validation data** (`/DSS`, which PAdES tools add for long-term checking): its `/OCSPs` and
  `/CRLs`, and those of each `/VRI` entry. Its `/Certs` and the `/VRI` entries' `/Cert` help find issuers.
- **The servers the certificates name**, when you ask ([Asking online](#asking-online)).

An answer counts only for what its issuer signed, wherever it was found, so an answer anyone could have added to the
file proves nothing unless the issuer made it:

- an OCSP answer must be signed by the certificate's issuer, or by an OCSP responder the issuer authorised: a
  certificate the issuer issued for OCSP signing, in date when the answer was made, which the issuer's own answers
  show wasn't withdrawn, unless it says it needs no check (`ocsp-nocheck`);
- a CRL must be signed by the issuer and be complete for the certificate: not a delta CRL, not an indirect one, not
  limited to some reasons, and covering certificates like this one (an authority's or not) and the distribution
  point it names;
- an answer with a critical extension LimarePDF doesn't know isn't used, nor an OCSP answer saying *good* that is
  signed with SHA-1 (one saying *withdrawn* still counts: forging it gains nothing). An OCSP server saying it doesn't
  know the certificate gives *not checked*.

### The time checked

The time checked is the earliest trusted timestamp showing the signature existed: its own embedded timestamp, or a
later document timestamp covering it. Without one, it is the time of checking. A timestamp's authority is checked
at the time a later trusted document timestamp gives, else now: a timestamp doesn't vouch for its own authority.

An answer saying the certificate wasn't withdrawn counts when it was current at the time checked (made before it,
with its next update after it), or was made after it while the certificate was still in date: authorities may drop
expired certificates from their lists, so a later answer is the best there can be. An OCSP answer that gives no next
update (its server always has newer information) is current for a day after it was made. An answer saying it was
withdrawn counts whenever it was made.

### Asking online

LimarePDF asks the servers only when you ask it to: **Check online** in Details, **Check signatures online** in
**Forms and sign > Digital signature** (also ☰ > Forms and sign > Digital signature, and the command search), or
`limarepdf-cli verify --online`. In the app the Digital signatures view and Details say *Asking the certificates'
servers…* meanwhile, and the status bar says what came of it.

- For each certificate of a trusted chain that no answer covers, it asks the certificate's OCSP server (its
  authority information access), else downloads its CRL (its CRL distribution points), and stops at the first that
  answers about it.
- For a signer or timestamp authority nothing trusted vouches for yet, it fetches the certificates of issuers
  missing from its chain, from the address the certificate gives for its issuer, up to ten up, so that a chain to an
  authority you trust can be found. Trust still comes from your list alone. One that can't be fetched is named in
  the status bar, with why.
- An OCSP request holds the certificate's serial number and SHA-1 digests of its issuer's name and key, as OCSP
  servers expect, and no nonce, so a server's answers made ahead can be given. A CRL and a certificate are plain
  downloads. Nothing of the document, its name or yours is sent (each server sees your network address, as any
  server you connect to does).
- Over plain HTTP only, as these servers are; an `https://` or `ldap://` address isn't asked. Straight to the
  server, never through a proxy, 30 seconds at most for each request (finding the server's address and trying each
  address it has included, so one that never answers leaves time for the next), and a server that sends LimarePDF
  elsewhere isn't followed. A request is made once in a check (a list several certificates name is downloaded once),
  at most 64 requests and 2 minutes in all: a certificate not reached by then is *not checked*, saying so (adding
  long-term validation counts its two rounds of asking together; its window's Cancel asks no server more, nor the
  timestamp server, and adds nothing). An OCSP answer is read up to 1 MiB, a CRL up to 20 MiB.
- What the servers answer is checked like any answer, kept while the document is open (the app) or for that run
  (the command line), and written into the document only when you add long-term validation ([Long-term validation
  in detail](#long-term-validation-in-detail)). A server that gives nothing usable is named on the certificate's
  *not checked* line, with why.

## Long-term validation in detail

**Add long-term validation…** in the app ([Long-term validation](signatures.md#long-term-validation) has the
steps) and `limarepdf-cli add-validation` put into the document what checks each of its signatures and document
timestamps offline, as Acrobat's *Add verification information* and the PAdES long-term formats (B-LT, and B-LTA
with a document timestamp) do.

- **What is gathered.** For each signer and timestamp authority your trust list vouches for: the certificates of
  its chain up to the trusted authority (the signer's own, when you trust the signer directly), and for each of
  them an answer saying whether it was withdrawn ([Revocation](#revocation)), from the document first and then
  from the servers, asked as [Asking online](#asking-online) says. A signer nothing trusted vouches for gets only
  what asking online fetches for it (its issuers' certificates), and its line says why it won't check offline.
- **The first revision** adds the document's validation information (`/DSS`): its `/Certs`, `/OCSPs` and `/CRLs`,
  and a `/VRI` entry for each signature, keyed by the SHA-1 of its `/Contents` and naming what that signature
  needs. What the document held there is kept, and nothing goes in twice. With a timestamp server, the same
  revision adds a document timestamp (`/Type /DocTimeStamp`, `/SubFilter /ETSI.RFC3161`) in a new invisible
  field, covering everything before it. The server is sent the digest of what it covers and a random number,
  nothing of the document, and it is asked as signing's timestamp is ([Timestamps](signatures.md#timestamps)).
- **The second revision**, with a document timestamp, adds that authority's own certificates and answers, which
  can be asked for only once its timestamp is in hand, so that the document timestamp checks offline too. Its
  answers must be current: a document timestamp is checked at the time of checking, as nothing later vouches for
  its time.
- Both revisions go after what was signed ([Saving a signed document in
  detail](#saving-a-signed-document-in-detail)), and are what the rules allow after any signature, a certification
  allowing no changes too. A password-protected document keeps its protection, as when signing ([Protected
  documents](#protected-documents)); its password is needed.
- **Before it is handed out**, the result is checked like any signed file: every signature as it was, the document
  timestamp valid, and each signature the answers covered checking offline from what the file holds alone. If any
  doesn't, nothing is written.
- **What can be had is added.** A certificate no answer can be had for leaves its signature's line saying it won't
  check offline, and why, and the rest goes in; adding again later asks only for what is still missing. When a
  timestamp server is set and no timestamp comes, nothing is added, and the error says why (the app offers **Add
  without timestamp**; on the command line, leave out `--timestamp`). When there's nothing to add, nothing is
  written, and the reason is given for each signature.
- **Adding again** with a timestamp server adds a new document timestamp even when nothing else is missing (and
  the answers its authority needs, if the document lacks them). Do that before the last document timestamp's
  authority's certificate expires, or is withdrawn, to keep the document checkable for longer: each timestamp
  vouches for the one before it.

The app's window names the servers the trusted certificates give before anything is asked (the certificates they
send may name more), and shows the outcome before you save. In the app the document must have no unsaved changes:
what is added goes after the file as opened or last saved.

### From the command line

```
limarepdf-cli add-validation contract.pdf -o contract-ltv.pdf --timestamp http://timestamp.digicert.com
```

It prints what was added, then a line for each signature and document timestamp the result holds, in signing
order:

```
Added 4 certificates, 2 OCSP answers, 1 revocation list and a document timestamp from timestamp.digicert.com; wrote contract-ltv.pdf.
1. Signature in field "Signature1" by "Jane Doe": checks offline.
2. Document timestamp in field "Timestamp1" by "Example Timestamp Authority": checks offline.
```

`--password` opens a protected input (the copy keeps its protection), and `--trust-file` uses another trust list
than LimarePDF's own, as `verify` does. Without `--timestamp`, the validation information goes in alone. It exits
with 1, writing nothing, when no timestamp could be had or there's nothing to add.

## Digital IDs in detail

The steps for making, importing, exporting and removing IDs in the app are in
[Digital IDs](signatures.md#digital-ids).

**The Digital IDs window** lists your IDs; pick one to see its certificate, key, validity and SHA-256
fingerprint. Making, importing and
exporting run in the background and the window shows when they are done. If one fails, its form comes back with
what you typed and the reason: a wrong password under the password, anything else (such as a file that can't be
read or written) at the end of the form. The passwords are cleared, as they always are once used, so type them
again to try again. When the ID is kept but something after that didn't work (it couldn't be made the default,
or your system couldn't confirm a file is safely on disk), the window says so in a warning: the ID is there, so
don't make or import it again. The same rules apply as on the command line, described below, which prints such
warnings starting with `warning:` and still succeeds.

IDs are kept in the `ids` folder of LimarePDF's settings folder: `~/.config/limarepdf/ids/` on Linux,
`~/Library/Application Support/limarepdf/ids/` on macOS, `%APPDATA%\limarepdf\ids\` on Windows. Each is one PKCS#12 file
(`.p12`), the same kind of file Acrobat, Windows and macOS use. Copy files *into* LimarePDF with `limarepdf-cli id import`, not by
putting them in the folder.

### Making a digital ID

```
limarepdf-cli id create --name "Jane Doe" --organisation "Example Ltd" --email jane@example.com
```

LimarePDF asks for a password twice: at least 8 characters, and a long one is better, because anyone who gets a copy of
the file can try passwords on it at their leisure. The organisation and email address are optional. Making the ID
takes a few seconds.

The ID is like the self-signed IDs Acrobat makes: an RSA key (3072-bit, where Acrobat's are 2048-bit), a certificate
signed with SHA-256 and valid for five years from today, its key allowed for digital signatures and
non-repudiation, and meant for email protection and Adobe's authentic documents, as Acrobat's are. The email
address is in the name and also as the certificate's alternative name. LimarePDF checks that its own trust checks would
accept the new certificate before keeping it.

"Self-signed" means nobody vouches for the name in it: your signatures show as *not confirmed* to others until they
trust your certificate. Send it to them (`limarepdf-cli id export jane-doe -o jane.cer`) and tell them its SHA-256
fingerprint another way, such as by phone, so they can check the file is yours.

The ID made, imported or signed with last is the **default**, the one signing uses unless told otherwise.

### Importing a digital ID

```
limarepdf-cli id import work.p12
```

LimarePDF asks for the file's password. It reads `.p12` and `.pfx` files from Acrobat, Windows, macOS, OpenSSL and
certificate authorities, with the encryptions in use, old and new: AES and 3DES (PBES2 with PBKDF2), the older
3DES and RC2 encryptions, and the integrity checks HMAC-SHA-1 to HMAC-SHA-512 and PBMAC1. The ID keeps its
password, re-encrypted with LimarePDF's own settings (see [security notes](#security-notes)); the file you imported is
left as it was, so keep it safe or delete it. `--name` chooses the ID's name in LimarePDF; by default it comes from the
certificate. An ID from a certificate authority keeps the authority certificates that came with it.

LimarePDF refuses a file it couldn't sign with, and says why:

- a key LimarePDF can't sign with: RSA shorter than 2048 bits (not safe) or longer than 4096 bits (Acrobat can't check
  it), elliptic curves other than P-256 and P-384, or other kinds of key;
- an RSA key that the key file or the certificate allows only for RSA-PSS signatures: LimarePDF signs RSA in the
  older PKCS#1 v1.5 way, which such a key mustn't be used for;
- a certificate whose key isn't allowed to sign, or that is meant for other uses than signing documents (the same
  rules as [trusting a signer](#what-limarepdf-checks-before-trusting));
- a file without an integrity check, or protected by a public key instead of a password;
- a file with no key (a certificate on its own: trust it with `limarepdf-cli trust add` instead), with several keys, or
  whose certificate doesn't belong to its key;
- an ID that is already in LimarePDF.

An expired ID is imported, so you can keep and export it, but LimarePDF won't sign with it; `limarepdf-cli id list` marks it.

### Exporting a digital ID

```
limarepdf-cli id export jane-doe -o jane.cer
limarepdf-cli id export jane-doe -o jane.p12
```

To a `.cer` file, LimarePDF writes the certificate only (DER, as Acrobat exports it): no key, safe to share, for others
to trust your signatures. To a `.p12` or `.pfx` file, it writes the ID with its key, to use in another app or keep
as a backup somewhere safe; it asks for the ID's password and protects the file with the same one, or with a new
one with `--new-password`. Anyone with that file and its password can sign as you.

### Listing and removing digital IDs

`limarepdf-cli id list` shows each ID with a number, its name in LimarePDF, the default, its certificate, key, validity and
fingerprint, and warns about files in the folder that other users could read or that LimarePDF can't list. `limarepdf-cli id
remove 2` (or a name) deletes an ID after you type `yes`: it can't be undone, and the ID can't sign again unless you
have an exported copy. Signatures already made with it stay valid.

## Signing in detail

The steps in the app are in [Signing](signatures.md#signing).

What you sign is the document as it is in LimarePDF, with every change made since you opened it. Those changes go into
the same new revision as your signature, so earlier signatures judge them (and fill-and-sign items are drawn in or
locked, as described below). A document that had no signature fields when it was opened is written out in full
first and then signed; it has no earlier signatures to keep. So is one you applied redactions to or removed hidden
information from, so that nothing removed stays in the file; if it already has signatures, LimarePDF asks you to save it
first (which breaks them, see [Saving a signed document](#saving-a-signed-document-in-detail)).

**When your changes would show on earlier signatures as not allowed** (a page turned or edited, for example), LimarePDF
stops before asking where to save and says which earlier signatures would report which changes. **Sign anyway** goes
ahead at once, with the password you typed; Cancel leaves everything as it was. Earlier signatures stay valid for the
version they signed either way.

The password is used once and then overwritten in memory: after a wrong password, or after the question above, you
type it again. It is never saved or logged. (egui, the app's interface library, may hold copies of typed text in
memory until it is redrawn or LimarePDF closes; none is written anywhere.)

### From the command line

```
limarepdf-cli sign contract.pdf -o contract-signed.pdf --page 2 --rect 350,600,200,60
limarepdf-cli sign form.pdf -o form-signed.pdf --field Approver --reason "Approved" --location Ottawa
limarepdf-cli sign form.pdf -o form-final.pdf --field Director --lock-document
limarepdf-cli sign form.pdf -o form-signed.pdf --field Approver --timestamp http://timestamp.digicert.com
```

The first puts your signature in a new box on page 2: 200 by 60 points, 350 points from the left and 600 from the
top of the page as shown. The second signs the document's empty signature field named `Approver` (`limarepdf-cli verify`
lists empty fields by name). The third signs `Director` and locks the document after it (see
[Locking the document](#what-signing-does) below). LimarePDF asks for the ID's password; `--password-file` reads it from a file instead, and
`--id` chooses another ID than the default (its number or name in `limarepdf-cli id list`). The ID you sign with becomes the
default; when that can't be noted, a `warning:` line says so after the signed file is written, and the command still
succeeds. In the app, the Signed message says so. `--reason` and `--location` are your own statements, shown with the signature by every reader. On the
command line, signing adds only the signature (and draws in fill-and-sign items).

`--timestamp URL` has the timestamp server at that `http://` address stamp the signature (see
[Timestamps](#what-signing-does) below), and the output names it. The address is read before the password is asked
for, so one that can't be used (an `https://` one, say) fails at once. When no timestamp comes, nothing is written
and the command fails, saying why; leave `--timestamp` out to sign without one.

### What signing does

The rest applies to signing in the app and from the command line alike.

**What LimarePDF writes**, as Acrobat does by default: an `adbe.pkcs7.detached` signature (CMS) with SHA-256 (SHA-384 for
a P-384 key), carrying your certificate and, for an ID from a certificate authority, the authority certificates
that came with it; the signing time from your computer's clock; the signer's certificate named inside the signed
data (ESS signing-certificate-v2, so a certificate with the same key can't be put in its place); when you ask for
one, a timestamp from a timestamp server (below); and the signature field's look. The look is always visible: on the
left your name in handwriting (or your own signature: in the app your saved fill-and-sign signature, on the command
line a picture with `--image`; `--style` picks the handwriting), on the right "Digitally signed by NAME" and "Date:
2026.10.16 14:23:05 -04'00'" in your computer's time zone, as Acrobat shows it. On a turned page the look is turned
with it, so it reads upright.

**Timestamps** (the timestamp server in Settings > Signing and the signing window's tick box, `--timestamp` on the
command line; [Timestamps](signatures.md#timestamps) for the steps). Once the signature's value is made, LimarePDF
sends the server an RFC 3161 request over plain HTTP: the SHA-256 digest of that value, a random 64-bit number (the
nonce) and a request for the authority's certificate, nothing else. The token it answers with goes into the
signature as its timestamp (an unsigned attribute, `id-aa-timeStampToken`), as Acrobat writes one. Before using it,
LimarePDF checks it as checking a signature would, and refuses it, saying why, unless the authority's signature over
it checks, it is over that digest made with SHA-256, it carries the number sent, the authority's own certificate
meets RFC 3161's profile (its uses, as in [What LimarePDF checks before
trusting](#what-limarepdf-checks-before-trusting); its issuers are judged when someone trusts it) and is valid at
the time given, the authority's RSA key, if it has one, has at least 2048 bits, and nothing in it uses SHA-1. A
token checking would warn of is of no use to you, so none is written. The signature keeps 16 KiB more room for the
token; a larger one (an authority that sends many certificates) is asked for again with room made for it, and the
signature is made again around it. An answer is read only up to 1 MiB, within 30 seconds of starting to look up the
server, straight from the server and never through a proxy. An `https://` address, an address with a user name and a
redirect are refused, saying why; the token is signed, so plain HTTP loses nothing. When no timestamp comes, nothing
is written: the app asks whether to sign without one, and the command line fails. Cancel in the signing window
before the server is asked asks it nothing; once asked, its answer is left unread. Either way nothing is signed. The
token's time doesn't change the signature's look, which shows your computer's time as Acrobat's does.

**Earlier signatures stay valid.** The signature is added after the file's existing bytes, in one new revision,
and nothing before it changes. A second signer's signature shows on the first one as *signed in field …*, an
allowed change.

**Certifying** (Certify… in the app, `--certify` on the command line) is the author's signature, which also says
what others may still do: make no changes (`no-changes`), fill in forms and sign (`forms`), or that plus add
comments (`comments`). A document can be certified only before anyone
signs it, as in Acrobat. After a certification, LimarePDF signs only in the signature fields the document already has
(a new visible signature field is a change the certification doesn't allow), and not at all when it allows no
changes.

**The document's rules are followed.** LimarePDF refuses, and says why, to sign: a field an earlier signer locked; any
field once an earlier signer locked the whole document; a field that is already signed, read-only, or not a
signature field. When the field you sign locks other fields (Acrobat's "Mark as read-only" in the field's
properties, **When signed, lock** in LimarePDF's, see [Making forms](making-forms.md#set-a-fields-properties)), LimarePDF
makes those fields read-only and records the lock in the signature, so later changes to them show as not allowed.
The lock signed is the field's as it is in LimarePDF, also one chosen and not yet saved.

**Locking the document** (**Lock the document after signing** in the app, `--lock-document` on the command line,
Acrobat's "Lock document after signing") locks every field and allows no change at all after your signature, so
nobody can sign the document again: the app says so as soon as **Sign with digital ID** is chosen, once the
document's signatures are checked, and the command line refuses. Only the last signature can lock it: while another signature field is still
empty, the app doesn't offer it and the command line refuses, naming the field, as nobody could sign that field
after. It isn't offered when certifying, as a certification says itself what may change. LimarePDF writes the lock
as Acrobat does, in the signature and in the field's lock; earlier signatures take the field's lock written as part
of signing (see the table in [Changes after signing](#changes-after-signing)), though pyHanko doesn't (see
[Compatibility](#compatibility)). A field whose lock locks the document already (set in Acrobat) does so when
signed; the signing window says so.

**Fill-and-sign items** (your signature, initials, marks and text put down with them) are drawn into the page
before signing, so they become part of what you sign. On a document someone already signed they are locked in
place instead, because drawing them in would change the page, which the earlier signatures don't allow.

**Forms that ask readers to draw their fields** (a setting some form tools leave on, which makes each reader show
the values its own way) have their fields drawn by LimarePDF and the setting turned off before the first signature, so
every reader shows what you signed.

**LimarePDF checks before writing.** The signed file is checked the way `limarepdf-cli verify` checks any file: the new signature
must be valid, cover the whole file, name your certificate and have no warnings, and every earlier signature must
check as it did before. Before that, the new revision is read back and must hold exactly what was meant. If any of
this fails, nothing is written. A file whose structure LimarePDF had to repair to open it is written out in full first,
when it has no signatures yet (the message says so); with signatures, LimarePDF refuses rather than break them.

**What you see is what you sign.** A PDF can mark one of its parts as deleted, or keep a copy of a part where the
file's index doesn't list it, and PDF apps don't all treat such parts alike: one shows them, another doesn't. LimarePDF
reads files as the PDF standard says and leaves those parts out. When something in the file still uses such a part,
or LimarePDF can't read a part the way other apps do, apps may show different content, so LimarePDF doesn't add a signature to
the file as it is. With no signatures yet, it writes what it shows out in full first (the message says so), and the
signature covers exactly that in every app; with signatures, it refuses, because writing the file out would break
them. A file that only deletes parts nothing uses any more, as ordinary editing does, is signed as usual.

## Saving a signed document in detail

**Save** and **Save as** keep a signed document's signatures. LimarePDF adds your changes after what was signed, as one
new revision, the way Acrobat saves signed files, and leaves every earlier byte as it was. Each signature stays
valid for the version it signed and lists your changes (see [Changes after signing](#changes-after-signing)), so a
comment or a filled-in field shows as an allowed change. Saving again adds another revision after that one. A
document you haven't changed is saved exactly as it was.

**LimarePDF checks before writing**, as it does when signing: the new revision is read back and must hold exactly your
changes, and every signature must check as it did before. If not, nothing is written.

**When the signatures don't allow your changes** (a page edited, turned, added or deleted; a comment on a document
certified for form filling only; any change to one certified for no changes), LimarePDF asks first, naming each signer
and what their signature will report. **Save anyway** writes it: the signatures stay valid for what was signed, and
every reader shows that the document was changed afterwards in ways the signers didn't allow. Save as a new file to
keep the signed original as it is. A change a signature already reports isn't asked about again.

**When LimarePDF can't add your changes after what was signed**, it says why and asks before writing the whole file
instead (*Break the signatures?*), which breaks every signature in the saved copy. That happens when:

- you applied redactions or removed hidden information: the signed version would still hold everything removed,
  and anyone with the file could open it, so only writing the whole file really removes it;
- you set a password for it (LimarePDF can add a password only by writing the whole file); a document protected
  already keeps its protection, as the revision added is encrypted as the file is (see
  [Protected documents](#protected-documents));
- the file is damaged (LimarePDF repaired it to open it), other PDF apps may read it differently from LimarePDF (see [What
  signing does](#what-signing-does)), or LimarePDF can't add to its cross-reference layout reliably (some files from older
  Acrobat versions);
- your changes remove a signature, as flattening the form does;
- the result didn't read back or check correctly, which would be a fault in LimarePDF.

**What you delete stays in the signed version.** A comment you delete, a page you remove, a value you overwrite:
the version that was signed still holds it, and anyone with the file can open that version
([The version that was signed](#the-version-that-was-signed)). Signed PDFs work this way in every editor. To remove
something for good, use Redact or Remove hidden information, which write the whole file and break the signatures.

**Form fields are shown, not redrawn.** When a signed form has fields without a drawing of their own, LimarePDF draws them
on screen and in print but doesn't write those drawings into the document, so saving adds only what you changed.

**The question offers Save as…**, to save a new file instead and keep the signed original as it is; asked during
Save As, it doesn't. Writing the whole file of a password-protected document writes it without its protection, as
any other save does, and *Break the signatures?* says so.

### Protected documents

A password-protected document is signed, and saved once signed, keeping its protection. The revision added is
encrypted as the file is: with the file's own key, from its own encryption dictionary, which stays as it was, so the
same passwords open the file, with the same permissions, in every reader. The signature's value, the hexadecimal
`/Contents`, is written in the clear, as the standard asks: it is signed over the rest of the file's bytes, encrypted
as they are. A document with no signatures yet is written out in full first, as any other is (above): written with
the protection it was opened with, its key and identifier kept, then signed. A file whose identifier would change, or
an edit to its encryption dictionary, is refused, as either would change the key.

It is opened with its open password, or with its permissions password; one that opens without a password is read
with none. The permissions apply to signing as Acrobat reads them (ISO 32000-1, table 22): signing an empty
signature field needs filling in form fields allowed (revision 2 of the standard security handler has no bit of its
own for that, and commenting allows it), and a new signature box, or certifying, needs modifying allowed as well,
as both add a field. When they don't allow it, signing is refused unless the document was opened with its
permissions password, which lifts them: the app asks for it before the signing window opens, and
`limarepdf-cli sign` says so before asking for the ID's password. Saving a signed protected document's changes is
judged by its signatures alone, as any signed document's are.

A password set to apply when you save (Password security, or `limarepdf-cli encrypt` on a signed input) can't go
into an added revision: the new password needs a new key, and the whole file written with it. Signing is refused
while one is set, and saving writes the whole file, breaking the signatures, after asking. A save that writes a
protected document's whole file leaves it unprotected in its tab too: what is signed after has no protection, as
the file then has none.

### From the command line

Every command that edits a document (`limarepdf-cli set-info`, `limarepdf-cli stamp`, `limarepdf-cli form fill`,
`limarepdf-cli annot remove`, `limarepdf-cli rotate` and the others) saves a signed input the same way. Where the app
would ask, the command writes nothing and says why, and a flag goes ahead:

- `--accept-disallowed` saves even when the signatures don't allow the changes;
- `--break-signatures` writes the whole file when the changes can't be added after what was signed (the cases
  above), which breaks the signatures. `limarepdf-cli redact` and `limarepdf-cli sanitise` always need it on a
  signed input, except `redact --mark-only`, whose marks are added after what was signed, and `sanitise --list`,
  which writes nothing.

```
limarepdf-cli form fill signed.pdf -o filled.pdf --set Name="Jane Doe"
limarepdf-cli rotate signed.pdf -o turned.pdf --pages 1 --degrees 90 --accept-disallowed
limarepdf-cli redact signed.pdf -o redacted.pdf --text "account number" --break-signatures
```

## What each result means

**Valid: not changed since NAME signed it.** The signed bytes are exactly as signed, the signature matches the
certificate it carries, and the signature is laid out the way the PDF rules require. Whether NAME is who signed
is on the Trust line ([above](#trusting-signers-in-detail)): when nothing in your list vouches for the signer, the status adds *LimarePDF can't confirm
who that is*, as Acrobat says "signer's identity is unknown" before you trust someone.

**Valid: only allowed changes since NAME signed it.** The signed part is intact, and everything added since is a
change the signer allowed, such as filling in the form, another signature or a comment. The changes are listed;
read them, because an allowed change can still change what the page shows (a form field filled in, a comment
placed over the text).

**Valid** for a **document timestamp**: a timestamp authority confirms the document existed like this at the time
shown. No person signed it.

**CHANGED: changed after NAME signed it in ways the signer didn't allow.** The signed part is intact, but
something added later is a change the signer didn't allow, or one LimarePDF can't recognise. The list says what. The
document as you see it may not be what was signed: look at the signed version ([above](#the-version-that-was-signed)), and ask the sender.
Anything but white space after what was signed counts, also when it isn't a revision of the document at all: data
closed with a second pointer back to the signed version, which readers skip, is reported (*the data at byte …,
after what was signed, is no revision of the document*), as the file is no longer the one that was signed.

**BROKEN: reason.** Not a genuine, intact signature:

- *the signed part was changed: its digest doesn't match*: bytes the signature covers were changed;
- *the signature value doesn't match the signer's certificate*: the signature wasn't made by that certificate's key;
- *the signature names a different certificate from the one it carries*: someone swapped the certificate;
- *something other than the signature value sits between the signed ranges*, *the byte range …*, *the signed part
  doesn't end where a version of the document ends*: the signature doesn't cover the document the way the rules
  require, the pattern of the known "signature wrapping" attacks;
- *the signature's dictionary was added after the version it claims to sign (a copied signature)*, *the signature
  value isn't inside this signature's dictionary*: a signature copied from another field or moved, a known
  spoofing attack;
- *the timestamp is for different data* (document timestamps);
- *the signer's certificate allows its key only for RSA-PSS …*: the certificate limits its RSA key to RSA-PSS
  signatures (RFC 4055), and this signature is of another kind, or the certificate also names the digest, the mask
  function or the shortest salt such signatures must use, and this one uses another digest or mask or a shorter
  salt (a longer salt is allowed). The same rules apply to a timestamp authority's certificate, and to each
  issuer's certificate in a chain, where a link that breaks them isn't a link (*the issuer's certificate allows its
  key only for RSA-PSS …*).

**Can't check: reason.** LimarePDF can't tell either way: an algorithm it doesn't support (MD5, RIPEMD-160, Brainpool
and P-521 curves), a missing or unreadable certificate, more than one signer in one signature (the PDF rules allow
exactly one), limits on an RSA-PSS key that it can't read (including a trailer field other than 1, the only one
RFC 4055 defines), an RSA-PSS signature that leaves out its parameters (the standard requires them; the signature
or one of its certificates says *leaves out its RSA-PSS parameters*), a signature that *names SHA-256 for what it
signs but is made with SHA-1* (or any other two digests), a mix the standards don't allow (RFC 5652, RFC 8933,
RFC 5753) in a signature or a timestamp, or data it can't read. Don't rely on such a signature without checking it
elsewhere.

### Warnings

A warning doesn't make a valid signature invalid, but is worth knowing:

- *uses SHA-1*: SHA-1 is no longer safe against forgery; a signature relying on it may have been forged. It counts
  wherever the signature relies on SHA-1: to digest the document, to make the signature value, or in a document
  timestamp. When the two differ, the algorithm names both, as in *SHA-1 for the document, SHA-256 for the signature*
  (`adbe.pkcs7.sha1` signatures digest the document with SHA-1 whatever the signer uses).
- *the embedded timestamp uses SHA-1*: the timestamp's authority signed with SHA-1, or the timestamp digests the
  signature it stamps with SHA-1, so its time may have been forged. The timestamp's digest is shown under it, both
  when they differ (*SHA-256 for the signature it stamps, SHA-1 for its own signature*).
- *uses a short RSA key*: under 2048 bits, which is no longer considered safe.
- *the signer's certificate wasn't valid at the signing time*: expired, or not yet valid, according to the signing
  time shown.
- *the signer's certificate isn't meant for signing*: the certificate limits its key to other uses.
- *the timestamp authority's certificate isn't meant for timestamps*, *… is also meant for other uses, but RFC 3161
  requires it to be for timestamps only*, *… doesn't insist on being used only for timestamps, as RFC 3161
  requires*, *… doesn't allow its key to sign*, or *the timestamp authority's key may also be used for other things,
  but RFC 3161 requires a key kept for timestamps*: the authority's certificate misses RFC 3161's profile (see
  [What LimarePDF checks before trusting](#what-limarepdf-checks-before-trusting)), so it isn't trusted.
- *the embedded timestamp can't be used*: the signature is still checked, but its time then comes from the signer's
  computer. The reason follows, for example a timestamp authority whose certificate wasn't valid at that time or
  that uses a short RSA key.
- *extra data follows the signature value*: unusual, harmless to the check itself.
- *the same signature is used by more than one field*: a sign of tampering.
- *the signature's details were replaced after signing*: the reason, name or time was changed in a later addition;
  LimarePDF shows the values that were signed.
- *this certification isn't the first signature*, *the document's permissions don't point to this certification*:
  the certification doesn't follow the rules, so its limits may not hold.

### NOT TRUSTED reasons

A certificate you trust, or one leading to an authority you trust, failed a check:

- *you trust "NAME", but the certificate … wasn't valid at the signing time*: signed before the certificate's
  validity began or after it ended (by the signing time shown).
- *… has the same name as "NAME", which you trust, but is a different certificate*: a self-made ID or authority
  calling itself by a trusted name. Someone may be impersonating them, or they made a new ID; ask them, and trust
  the new one only after comparing its fingerprint.
- *… names "AUTHORITY", which you trust, as its issuer, but the issuer's signature on the certificate doesn't
  match*: a certificate claiming to come from a trusted authority that didn't issue it. Treat it as forged.
- *it was issued under "AUTHORITY", which you trust, but …*: the chain reaches a trusted authority but a link fails:
  an issuer that isn't a certificate authority or may not sign certificates, an issuer whose extended key usage
  leaves no document-signing use (*the certificate of "NAME" doesn't allow it to issue certificates for signing
  documents*, or *… for the uses the signer's certificate is meant for*; *… for timestamps* for a timestamp
  authority), too many authorities for a path length, an expired intermediate, SHA-1 or a short RSA key, name
  constraints, an unknown critical extension, or no certificate policy running through the chain when one is
  required.
- *the signer's certificate doesn't allow its key to sign* or *is meant for other uses than signing documents*:
  for example a web server's certificate.
- *… has a 1024-bit RSA key*, *repeats an extension*, *has a critical extension LimarePDF doesn't know*.
- *the certificate of "NAME" was withdrawn by its issuer on DATE (reason), before the time a trusted timestamp
  gives*, or *…, and no trusted timestamp shows it was signed before that*: an answer from the issuer says the
  certificate was revoked ([Revocation](#revocation)).

None of these change the signature's own status: the document may still be unchanged since that key signed it.
They mean LimarePDF can't vouch for who holds the key.

### Signing times

A signing time comes from a **timestamp authority** when the signature carries a valid timestamp from an authority
you trust; otherwise from **the signer's computer**, which can be set to any time. Certificates are checked for
trust at this time, so without a trusted timestamp the check relies on the signer's claim of when they signed.

A timestamp from an authority you haven't trusted is still shown, on the Timestamp line, as *claimed by* that
authority, but its time isn't used: anyone can make a timestamp that names any time, so it counts only once you
trust whoever made it. Trust the authority, or the authority that issued its certificate, and the signing time
becomes the timestamp's. For an embedded timestamp, press **Trust the timestamp authority…** in the signature's
Details (or run `limarepdf-cli trust add FILE --signature N --timestamp`, which `limarepdf-cli verify` suggests on
the Timestamp line); **Trust an authority…** (`--authority`) also offers the authorities the timestamp carries.
Compare the fingerprint with the timestamp service first, as for a signer. A document timestamp has its own
**Trust this authority…** button, and its time is shown as *claimed by a timestamp authority that isn't trusted*
until you trust it.

### Certification and locked fields

A **certification** is the author's signature, which also says what may change afterwards: nothing, filling in
forms and signing, or that plus comments. LimarePDF shows the level. A signature can also **lock** form fields: all of
them, some, or all but some, and (PDF 2.0, Acrobat's "Lock document after signing") limit what may change in the
whole document, like a certification does. Acrobat writes that limit in the signature and in the signed field's
lock; LimarePDF takes the stricter of the two (pyHanko reads the field's alone) and reports the signature as having
locked the document.

## Changes after signing

A signed PDF can still be changed: the changes are added to the end of the file, and the signed part stays as it
was. That is how a form is filled in after the first signature, or a second person signs. It is also how a signed
document can be altered, so LimarePDF compares each version with the next and judges every change by Acrobat's rules:

| Change | After an ordinary signature | Certified: form filling and signing | Certified: also comments | Certified: no changes |
| --- | --- | --- | --- | --- |
| Form field filled in | allowed | allowed | allowed | not allowed |
| Form field made read-only (signing a field that locks it) | allowed | allowed | allowed | not allowed |
| Signed in an empty signature field | allowed | allowed | allowed | not allowed |
| A signature field's lock made no looser as it is signed (Acrobat's "Lock document after signing") | allowed | allowed | allowed | not allowed |
| Signature field added (signed or not, without actions) | allowed | only if invisible | only if invisible | not allowed |
| Comment added, changed or removed | allowed | not allowed | allowed | not allowed |
| Form settings for filling in (fonts) | allowed | allowed | allowed | not allowed |
| Document timestamp, validation data | allowed | allowed | allowed | allowed (a timestamp only if invisible) |
| Document information and metadata | allowed | allowed | allowed | allowed |
| Page content, pages added or removed | not allowed | not allowed | not allowed | not allowed |
| A signature changed or removed | not allowed | not allowed | not allowed | not allowed |
| Form field added (other than a signature field), or changed beyond its value | not allowed | not allowed | not allowed | not allowed |
| Links and other annotations that aren't comments | not allowed | not allowed | not allowed | not allowed |
| Actions and scripts, document structure | not allowed | not allowed | not allowed | not allowed |
| Anything LimarePDF doesn't recognise | not allowed | not allowed | not allowed | not allowed |

A certification limits every signature in the document, not only its own. Each signature's own locks apply on top:
a locked field may not be filled in or signed (a document timestamp is still allowed). When a change is refused,
the reason says which rule: *never allowed after signing*, *the certification allows only …*, or *this signature
locked it*.

Each version a later signature signed is compared with the one before it, so a change made and undone between two
signatures still counts against both: the second signer signed something the first didn't. This holds for every
later signed version, also one past the 100 versions LimarePDF opens and one signed by a signature it can't check;
a later version other apps may read differently is refused for every signature before it, and so is a later
signature signing a part of the file that isn't one of its versions.

### How LimarePDF judges a change

Every object that differs is judged by each part it plays in the newer version: page content, a comment, a form
field's value or appearance, a signature, the document's structure. A change is allowed only when every one of
those parts allows it. So an object that is both page content and, say, a comment's appearance can't be changed
as "just a comment". Pointers from one structure to another (a bookmark to a page, a tag to an annotation) don't
count as parts. An object the data of what is drawn refers to (marked content's text, which Poppler reads, say) is
part of that drawing: changing it changes the page's content, or the comment's appearance. A signature field
added with an action on it or on its widget (one run when its page opens, say)
is refused for the action, even where adding the field is allowed: the field is listed as added beside the refused
action. Signing in a field counts as signing only when LimarePDF lists that signature, since nothing else checks it:
one it doesn't list (in a field nested more than 32 levels deep, say, or on one of a field's widgets rather than the
field itself) is refused as a signature it can't check, and so is an earlier signature put in a field, as nothing
was signed there. A signature field's widgets are judged with the field,
whether they are the field itself or kids of it: their drawing may change as the field is signed, and not after. A
form field moved into a signature field or out of one,
moved under another field or listed again under one, or renamed by a change to a field above it is refused too, and
so is a signature field added with a field of another kind inside it (a text field, say), as adding one is never
allowed, on its own or not. So is any change to a field whose `/Parent` names a field other than the one listing it,
or to that field when nothing else lists it, as readers that go by `/Parent` would give it another name, type or
value. A signature field added around one signed earlier counts as added, not as signed.

LimarePDF reads the later additions with its own strict reader rather than the lenient one it uses to open files, and
refuses as malformed:

- a later revision that doesn't lead back to the signed version, or data after the end of the file;
- a cross-reference section Poppler can't read as written, which makes it scan the whole file for objects and take
  the last copy of each it finds: one making room for more than 8,388,608 objects (the newest trailer's `/Size`, a
  cross-reference stream's, or a subsection reaching past that number; Poppler 26 can't make room for more than
  16,777,216, older versions for more than 33,554,432, and a machine short of memory for fewer); a cross-reference
  stream's object number, a generation or a compressed object's index above 2,147,483,647, or an offset above
  9,223,372,036,854,775,807, which Poppler takes as damage; or a cross-reference stream's type wider than 4 bytes. A
  signed file whose own sections are like this opens as a file other apps may read differently, so its signatures
  show *can't check*;
- cross-reference information other apps may read otherwise: a cross-reference stream naming another
  (`/XRefStm`); a mixed (hybrid) section whose table frees an object its stream places, or an object freed that
  LimarePDF's PDF library still reads as in use; an object given two different entries in one section; a stream
  whose rows are under 3 bytes wide; a pointer to a section that lands near it rather than on it; or a version
  taking its catalog or encryption from another section, or whose encryption dictionary other apps may read
  otherwise;
- a cross-reference table subsection of more than one entry that starts at object 1 with a free entry: Poppler (for
  one at offset 0 with generation 65535) and pdf.js (for any) take it for one that should start at 0, as files from
  IBM's patent server have it, and read each entry as the object before. A signed file whose own table is like this
  shows *can't check*. A subsection of that free entry alone deletes object 1 for LimarePDF but not for them, which
  is refused when object 1 is still used, as for any object deleted but still used;
- a number below the size (the newest trailer's `/Size`, or past the highest number listed) that no cross-reference
  section lists, when the newest section is a table and a later section than the oldest lists every number below it:
  Poppler reads the older sections only as it needs them, and when it looks up each number in turn (as it does for a
  long string, or for stream data it can't frame), it reads the oldest section last, doesn't find that number there
  either, and scans the whole file for objects, as for a reference to a missing object (below). A signed file whose
  own sections are like this shows *can't check*;
- a file other apps take as linearized (its first object a linearization dictionary whose `/L` is the file's
  length) that they may read otherwise than LimarePDF: Poppler and pdf.js then read the cross-references from just
  after that first object rather than from the end of the file and count the `/N` pages it gives, pdf.js opens the
  first page at the object `/O` names, and Poppler, when the newest section is a table, looks a number that section
  doesn't list up in the main table, 20 bytes a row from `/T`, and, when its hint tables read cleanly, takes each
  page at the object they give, without the page size, crop, rotation or resources it inherits. So such a file is
  refused when they may start reading elsewhere (or its first object doesn't end in its first 1,024 bytes), count
  other pages, open another first page, take other pages from the hint tables or pages inheriting any of those, or
  read the hint tables, or a number in that dictionary, otherwise; and with bytes before the header, when `/L` is
  its length counted from either, as their offsets may count from another place. An object whose main-table row
  Poppler reads otherwise is refused where it is used. A signed file that is like this shows *can't check*;
- an object whose cross-reference entry points into the signed part, outside its own revision, or at another
  object (the published "shadow" attacks that re-point objects at content hidden in the signed file);
- an object that can't be read, or that LimarePDF and its PDF library read differently;
- a cross-reference stream, or an object stream holding an object in use, whose data other apps may decode
  differently: compressed data that is damaged (cut off, or with a wrong header or checksum), which LimarePDF's PDF
  library decodes as far as it can where some apps fail and may then scan the file for objects no section lists;
  decoding parameters out of range, written as references, under abbreviated names, or for the rarely used TIFF
  predictor, which apps read differently;
  or data in a format other than the usual Flate compression, or marked with an empty list of formats. A signed
  file whose own streams are like this opens as a file other apps may read differently, so its signatures show
  *can't check*;
- an object stream holding an object in use whose objects apps may find in different places: LimarePDF's PDF
  library reads each at the place the stream's index gives, and some apps read each in a stretch as long as from its
  place to the next one's, but start every stretch early: by the first object's place or by where the objects begin,
  whichever is less. Others read the last object on past the end of the stream's data. So anything but white space
  and comments before an object (from either start); after one, anything but whole objects, `endobj`, white space,
  comments and a lone sign or point some apps read as 0 (so a `stream` keyword, or a sign ending the data, which
  some apps read on past and can't read as a number); offsets out of order; an object running past the next one's
  place or into what follows the data; a comment hiding where the next object starts; a comment ending the data with
  no line end after it (as after compressed data); a reference written with a sign; a name with a `#` not followed
  by two hexadecimal digits; a number with a sign inside it (but for minus signs after its point and a digit, which
  every app skips); an index with other white space than PDF's between its numbers or running into the objects
  without a space; data other apps may take otherwise, as for any stream (below); or more
  than a million objects or an object number above 2,147,483,647 (some apps then read none of them) is refused. A
  stream any entry names as an object stream is checked so, with or without its type;
- an object in use that other apps may find otherwise, also when it serves only as a stream's length: one listed in
  the cross-reference information that isn't written as one whole object followed by `endobj` or its stream data
  (`stream` after a dictionary counts with a line end after it, where all of them read a stream; without one,
  LimarePDF's PDF library reads the dictionary alone and other apps a stream),
  or whose header gives another number (a number may run straight into `endobj`, and a dictionary, array, string or
  name may instead be followed by the next object, the cross-reference information or the end of the file, which
  every app reads alike); a stream whose data other apps may take otherwise. With a whole-number `/Length`, written
  there or in an object of its own, followed by `endstream` and `endobj`, other apps take that much, and LimarePDF's
  PDF library must take the same, give or take white space at its end. With any other `/Length`, or none, other
  apps look for `endstream` themselves: pdf.js for `endstrea` or `endsteam` anywhere in the data, Poppler for the
  word, past comments, after the first token where a whole-number `/Length` ends or else where the data starts (when
  that token is `endstream`, it takes the data as long as `/Length`). So the library's data (as long as a `/Length`
  written with a decimal point, on to an `endstream` of its own finding, or none without a `/Length`) must be
  followed by a line end and `endstream`, perhaps with other white space and comments between, must hold neither of
  pdf.js's words, and must be what Poppler takes, give or take what is between. In an encrypted file, whose
  decrypted data can't show where white space ends, only data as long as a whole-number `/Length`, then
  `endstream` a line end at most apart, counts;
  one in an object stream numbered as the place in the file of an object
  listed outside it (pdf.js then takes the stream's copy of that object); one in an object stream LimarePDF's PDF
  library can't open; one in an object stream reached by a reference under a generation other than 0, which
  other apps follow and LimarePDF's PDF library doesn't; and, in an encrypted file, one holding `endobj` before its
  end, in a string, a comment or its stream data: LimarePDF's PDF library reads it only as far as that, where other
  apps read on, past a comment into a reference or a stream, or a stream's data as long as its `/Length`. Some apps
  read the encryption dictionary, and the objects it names, before they can decrypt, as written in the file: so an
  object it names that holds text or stream data, which LimarePDF's PDF library decrypts, is refused where it is
  used, and so is every object in an object stream holding one it names; when the encryption dictionary itself is in
  an object stream or can't be read as written, the whole revision is;
- a dictionary giving a key twice, at any depth, with its values written differently: LimarePDF's PDF library and
  pdf.js take the last value, and so does Poppler below 32 entries, but from 32 Poppler sorts them and may take
  another, and of a font resources dictionary it takes the first at any size. In an object, the object is refused
  where it is used, at any size; in cross-reference information, from 32 entries, the whole revision is. In an
  encrypted file, so is an object giving `/Contents` twice, its values written alike or not: Poppler decrypts the
  last twice, other apps once at most;
- a reference, followed from the catalog or the document information, to an object LimarePDF's PDF library doesn't
  have: when the newest cross-reference section is a table, Poppler can't read it, scans the whole file for objects
  and from then on reads every object from what it found; when the reference gives another generation than the
  object's entry, pdf.js reads the whole file again too. Either may then read any object otherwise, so the
  reference is refused where it is used. A missing or free object reached through a cross-reference stream under
  its own generation is read as null by every app, and other apps don't follow the trailer's other keys. Poppler
  follows references in what it draws too (a page's content, an annotation's appearance, a form, a pattern, a Type 3
  font's glyphs) where its drawing looks in a dictionary, such as an inline image's settings or marked content's:
  LimarePDF decodes that data as Poppler reads its filters (from `/F` and `/DP` where `/Filter` and `/DecodeParms`
  are missing, by short names such as `/Fl` too, through references), reads it as Poppler's lexer does and takes
  every `N G R` it reads, in a dictionary or not, as followed, and as used by the objects an object stream or a
  deleted entry hides. From an inline image on, Poppler finds where it reads on only as it decodes the image, so
  there every `N G R` written counts, in strings and the image's data too. Drawn data it can't decode, data whose
  `/Filter` and `/F`, or `/DecodeParms` and `/DP`, differ (pdf.js reads the other), a drawing larger than 256 MiB,
  or what is drawn past a gigabyte read or 65,536 references found in all, may refer to anything, so it is refused
  where it is used.

An object deleted while still in use, and an object the signed version referred to but didn't have, are refused
too. These are the shapes of the published shadow (hide, replace, hide-and-replace) and incremental-saving attacks.
A text field drawn on the page but missing from the form's list of fields, as in the published "replace" attack,
counts as an annotation that isn't a comment, so filling it in isn't allowed.

## Compatibility

- **Checking** agrees with poppler's `pdfsig` and OpenSSL on third-party signed files with known results (signatures
  from Adobe products, Italian, Spanish and German signers, PAdES with timestamps, and published attacks) and on
  LimarePDF's own signatures, which both call valid. Where they differ, LimarePDF follows the PDF rules, which makes
  it stricter in a few cases (see [Limitations](#limitations)).
- **Changes after signing** made by Adobe Acrobat and Acrobat Reader (a comment, a second signature), iText and
  PAdES tools are reported as allowed; the published attacks (shadow replace, a page added, a signature's look or
  reason replaced) are refused. The shadow hide sample shows *can't check*: the version it signs holds a stream
  whose stated length runs past its end, which other apps read differently.
- **Trust** agrees with OpenSSL's chain checks, except where LimarePDF is stricter by design (name constraints,
  1024-bit RSA authorities, SHA-1 links). EU qualified-signature chains are trusted once their authority is.
  Extended key usage differs from OpenSSL's S/MIME signing check in two ways: OpenSSL refuses an intermediate
  authority listing *any use* or code signing alone, which LimarePDF accepts (RFC 5280 says *any use* sets no
  limit, and code signing is one of Acrobat's signing uses); and above a timestamp authority OpenSSL checks no
  issuer's uses, where LimarePDF requires each issuer that lists its uses to allow timestamping. The timestamp
  authority's own certificate is judged as OpenSSL judges it.
- **Digital ID files** made by OpenSSL and Windows, in each form other apps write, can be imported, and OpenSSL
  reads the ones LimarePDF writes.
- **Saving a signed document** with a comment added keeps every signature valid in LimarePDF and `pdfsig` alike.
- **Long-term validation** LimarePDF adds passes pyHanko's AdES check (`pyhanko sign adesverify`) from what the
  document holds alone, where the signed document without it fails; OpenSSL accepts its document timestamp and
  every certificate and answer it holds, and qpdf finds the file sound. Poppler's `pdfsig` finds the signature
  valid but checks no document timestamp, pyHanko's own neither. The same holds with DigiCert's real servers,
  with one exception: when the root you trust is the cross-signed copy that DigiCert's timestamps carry (the one
  `trust add --authority` offers from them), that copy goes into the document, and pyHanko takes it for the
  signer of the root's own OCSP answer and refuses the answer. Trust the root's self-signed certificate instead
  (most systems have it). Acrobat hasn't been tried with it yet.
- **pyHanko** reads a document locked by its last signature as locked, but its change check reports the signatures
  before it as changed beyond what they allow when the lock was written in the field as it was signed, as Acrobat
  and LimarePDF write it: pyHanko takes no change to a field's lock as part of signing the field, only a lock the
  field had from before ([pyHanko #55](https://github.com/MatthiasValvekens/pyHanko/issues/55)). A field whose lock
  locked the document already when the form was made (pyHanko can make one) checks clean in pyHanko, signed in
  LimarePDF too.
- **Adobe Acrobat:** a document signed in LimarePDF with a self-signed ID shows in Acrobat Reader on Windows as
  signed with a self-signed certificate, with the signer's details in their places. The other round trips with
  Acrobat haven't been run yet, so where LimarePDF is stricter than Acrobat is still to be confirmed.

The full record, with the files used, is in [Testing](developer/testing.md#digital-signatures).

## Limitations

- Trust comes from your own list only. LimarePDF doesn't include Adobe's list of trusted authorities (AATL) or the EU's
  trusted lists, so a signature from a commercial or government authority that Acrobat shows as trusted is
  *not confirmed* in LimarePDF until you trust its authority.
- Trust is stricter than Acrobat where safety is in doubt: certificates signed with SHA-1, 1024-bit RSA keys in a
  chain, and authorities that set name constraints aren't trusted. Old documents from authorities that used SHA-1
  show *NOT TRUSTED* with that reason, even though the signature itself is valid.
- Certificates are checked at the signing time, which comes from the signer's computer unless the signature has a
  timestamp from an authority you trust, so a signer with a stolen key could claim a time when the certificate was
  still valid. [Revocation](#revocation) catches that once an answer says the certificate was withdrawn: without a
  trusted timestamp, a withdrawal at any time keeps the signer from being trusted.
- Timestamp authorities are held to RFC 3161's profile, which some services' certificates miss (an extended key
  usage not marked critical, say); such a timestamp isn't trusted. An embedded timestamp so damaged that it can't
  be checked at all is reported as a warning, but doesn't stop `limarepdf-cli verify --require-trusted` from
  passing; the signer's own time is used.
- Acrobat's `.fdf` certificate exchange files can't be imported; export the certificate as `.cer` or `.p7c`
  instead.
- Changes after signing are judged strictly where Acrobat's exact behaviour isn't documented, so LimarePDF may refuse
  changes Acrobat accepts: a new visible signature field after a certification (or a lock limiting changes), new
  pages from page templates, changes to the document's tags or other structure made while commenting, link
  annotations, and comments that carry actions. False alarms are better than missing an attack; a refused change
  is listed by name, so you can judge it.
- A change made and undone between two revisions that nobody signed is not reported: nobody signed it, and the
  file no longer shows it.
- An allowed change can still change what the page shows (a form field filled in, a comment placed over text).
  LimarePDF lists it; it can't tell whether that was the intent.
- Malformed later additions are refused even when another reader can repair them.
- A document too large to judge shows "the later additions are malformed: the document is too complex to check",
  never allowed: past 500,000 distinct nodes of its page tree or of its form fields, past 4,000,000 steps walking
  them, past 4,000,000 steps giving its objects their parts, or past 4,000,000 steps comparing its pages' annotation
  lists with the next version's. Walking them, each kid a node lists is a step, as is each 64 bytes of a field's
  name, so a couple of thousand fields that all list the same couple of thousand kids are enough; how deeply they
  nest isn't limited. Comparing annotation lists, each entry is a step, as is each change found for each page it
  shows on, and each comparison of two annotations written into a list directly (which the format doesn't allow),
  so a page or two with a couple of thousand of those is enough.
  Giving parts, each object in such an annotation is a step for each page sharing its list, so a thousand pages
  sharing 500 of them of ten objects each is enough there; an object shared by many pages costs each page after the
  first a step for each of its references that page reached already, so a hundred pages sharing resources of 100
  objects that each refer to the same 500 others is enough as well. Ordinary documents come nowhere near these.
- A form whose fields hold more than LimarePDF reads of a form (their names, values and options taking tens of
  megabytes, as no real form's do) may have signatures among the fields not read, so its signatures can't be
  checked ("reading the form's fields would take more than 67108864 steps"), and it can't be signed, or saved
  without writing the whole file.
- Files that PDF apps read differently (something uses a part the file deletes or doesn't list, or the file is
  damaged) are shown as the PDF standard says, which other apps may not do. Their signatures show *can't check*
  even where another app calls them valid, and LimarePDF signs such a file only by writing it out in full first, which it
  can't do without breaking signatures already in it (see [What signing does](#what-signing-does)).
- Revocation is checked from the answers the document holds, and online only when you ask
  ([Revocation](#revocation)); a certificate with no usable answer stays as trusted as it was, *not checked*. What is
  found online travels with the document only once you add long-term validation, and only for the chains you
  trust. Delta, indirect and partial CRLs aren't used, nor `ldap://` and `https://` addresses; the servers are
  asked straight, never through a proxy.
- Algorithms: RSA (PKCS#1 v1.5 and PSS, up to 8192 bits), ECDSA on P-256 and P-384, with SHA-1, SHA-224, SHA-256,
  SHA-384 and SHA-512. Brainpool curves (used by some European ID cards), P-521, MD5 and RIPEMD-160 can't be
  checked. RSA-PSS signatures must use MGF1 with the signature's own digest, and name their parameters.
- RSA-PSS key limits are checked as OpenSSL checks them, except for one: a certificate that limits its key to a
  trailer field other than 1 gives *can't check*, where OpenSSL 3.6 ignores that limit.
- Certificates must be properly DER-encoded; a few old signers wrote them otherwise, and those can't be checked.
- Adobe's Reader-enabling signatures (usage rights, which let the free Reader save forms) aren't listed, as in
  Acrobat.
- Signature fields must be in the document's form; a signature drawn on a page without a field isn't one.
- Saving a signed document adds your changes after what was signed, so whatever you delete stays readable in the
  signed version; redaction and removing hidden information write the whole file instead, which breaks the
  signatures (see [Saving a signed document](#saving-a-signed-document-in-detail)).
- Damaged signed documents, and those you set a new password for, can be saved only by writing the whole file,
  which breaks their signatures (LimarePDF asks first). Those with the older mixed (hybrid) cross-reference layout save with their
  signatures kept, like any other: LimarePDF reads every added part back before writing it, and if one wouldn't read
  correctly, it says so and offers to write the whole file instead.
- Objects LimarePDF writes again are written the way its PDF library writes them: a number stored as `612.0` comes out as
  `612`, and decimals beyond about seven significant digits are rounded. LimarePDF judges numbers by value, so this is no
  change to it; whether Acrobat agrees is to be confirmed in the round trips.
- Page commands (turn, delete, insert, reorder) also rebuild the document's page tree, so on a signed document the
  signature reports "pages added, removed or reordered" as well as the change itself. Both are not allowed after
  signing anyway.
- Each signature's signed version is opened to check it, so LimarePDF opens at most 100 of them, 1 GB together, for one
  file; signatures beyond that show *can't check*, saying why. This keeps a file crafted with very many versions
  from using up the computer's memory; real documents come nowhere near it.
- The app checks the file as opened or last saved, not unsaved changes; after a trust change made with
  `limarepdf-cli trust`, reopen documents that were already open.
- A file the PDF reader can't open at all can't be checked.
- In the app, a signature goes in a field or a box you choose on the page; it can't be moved or resized afterwards
  (sign again in a new copy instead).
- Without a timestamp ([Timestamps](signatures.md#timestamps)), a signature's signing time is your computer's claim,
  and once your certificate expires, checkers can't tell the signature was made while it was valid. A timestamp
  server is asked straight, never through a proxy, and over plain HTTP only. Signing adds no long-term validation;
  add it afterwards ([Long-term validation in detail](#long-term-validation-in-detail)).
- A password-protected document is signed only with its own protection: a new password needs the whole file
  written, so a document set to get one when saved isn't signed until it is saved and opened again (see
  [Protected documents](#protected-documents)). Certificate encryption isn't read at all.
- The text in a signature's look is in Helvetica, or for Polish, Czech, Greek, Cyrillic and other characters it
  lacks, its Liberation Sans face, and for Chinese, Japanese, Korean and single emoji an installed font that has
  them, embedded in the file (each signature's look has its own, so an earlier signature's part of the file stays
  as it was). A name LimarePDF can't write (in Hebrew or Arabic, say) is left out of the text ("Digitally
  signed"), and a handwriting style that can't show it isn't used. Every reader still shows
  the full name from the certificate.
- A document can be certified only before anyone signs it; after a certification, LimarePDF signs only in signature
  fields the document already has.
- On the command line, signing adds only the signature (and draws in fill-and-sign items); edits made in the app
  are signed along with the signature there.
- Digital IDs on smart cards and USB tokens, and those kept in the Windows certificate store or the macOS Keychain,
  can't be used directly: export them as a `.p12` or `.pfx` file (if the card or store allows it) and import that.
- LimarePDF signs with RSA keys of 2048 to 4096 bits and P-256 and P-384 keys; IDs with other keys (Ed25519, P-521,
  Brainpool, DSA) can't be imported. It signs RSA with PKCS#1 v1.5 only, so an ID whose key is allowed only RSA-PSS
  signatures can't be imported either.
- Exported `.p12` files use AES-256 with strong password stretching, which current Windows, macOS and OpenSSL read.
  Some older software only reads the older 3DES encryption, and some may not accept that much stretching; whether
  Acrobat imports LimarePDF's exported files is still to be tested.
- A forgotten password can't be recovered, by LimarePDF or anyone: make a new ID, and give the people who trusted the
  old one your new certificate.
- Add ID files with `limarepdf-cli id import`, not by copying them into the ID folder: LimarePDF can list an ID without its
  password only when its certificates aren't encrypted, as in the files LimarePDF writes, so most other files show as a
  problem there; and one that LimarePDF can't sign with is refused when it is opened.

## Security notes

Checking and digital IDs use pure-Rust cryptography crates, most from the RustCrypto project
([the list](developer/architecture.md#signature-crates)). LimarePDF reads the signature data with its own small
reader, which works on the bytes as written and never re-encodes what was signed. It reads and writes PKCS#12 ID
files with its own code on the same reader, checked against OpenSSL (see [compatibility](#compatibility)), and
writes the signatures it makes with its own small writer.

**Checking** treats every signed file as possibly hostile. Malformed signature data, certificates, dates and
cross-reference sections are refused with a reason, and work is bounded: how deeply data may nest,
how many certificates are tried when building a chain, how many cross-reference sections and objects are read, and
how many signed versions are opened (see the limitations). Text from the file (names, reasons, field names, and the
reasons a check failed) is cleaned before it is shown, in the app and on the command line: line breaks, control
characters (terminal escape codes among them) and invisible characters that reorder text are removed, so a name
can't pose as a different one or rewrite the terminal. `--json` output keeps the text exact, as JSON escapes it.

**What a signature covers** must read the same in every app, or "no changes since" means little. LimarePDF's PDF library
on its own reads some files differently from the PDF standard: it keeps parts a later revision deletes, and takes
copies an object stream holds where the file's index doesn't list them. So every file LimarePDF opens is also read with
LimarePDF's own strict reader of the cross-reference sections, from the newest back to the first, and the two readings
are compared: parts the standard's reading doesn't have are dropped, so LimarePDF shows what the standard says. When
something still uses a dropped part, or LimarePDF can't read a part the way the standard says (the library repaired or
misread it, or couldn't read it at all), apps may show different content; poppler, for one, rebuilds such files by
scanning them and shows the dropped parts. A signature whose signed version is like that shows *can't check*, with
the reason, never *no changes since* (`limarepdf-cli verify` exits with status 1), and a later revision like that is a change
no signature allows.

**Signing** never hands out a file it hasn't checked: the new revision is read back with LimarePDF's strict reader and
compared object by object with what was meant, and the signed file is then checked like any other (see
[What signing does](#what-signing-does)). The space for the signature is sized by a trial signature first, and only the two
placeholders in the signature's own object are filled in, found where the new revision's cross-reference section
says that object is. The ID's key is used only for the signature and wiped from memory with the ID. Signing and
saving a signed document add to a file only when the comparison above found nothing apps may read differently, and
the new revision must read back the same way; otherwise a file without signatures is written out in full, as LimarePDF
shows it, and one with signatures is refused.

**RUSTSEC-2023-0071**, a timing leak when an RSA private key is used, is fixed in `rsa` 0.10.0, which LimarePDF uses.
LimarePDF also blinds its RSA signatures. CI checks every change against the RustSec advisories with `cargo deny`,
with no vulnerability set aside (only four notices that crates the window toolkit uses are unmaintained, none a
known vulnerability), and a release waits for it to pass;
[releasing](developer/releasing.md) has a step to look for final versions and new advisories before each release.

**Digital IDs** are as safe as their passwords. In the files LimarePDF writes, the key is encrypted with AES-256, using a
key stretched from your password by PBKDF2-HMAC-SHA256 with 600,000 iterations (OWASP's current figure); the
file's integrity check is HMAC-SHA256 with 1,200,000 iterations of the PKCS#12 derivation, which costs as much to
guess through as the key does. In LimarePDF's own folder the certificates aren't encrypted (they are public, and it lets
LimarePDF list IDs without asking for passwords); in exported files they are, as other apps write them. LimarePDF never stores
a password, writes it to a log, or takes it on the command line; the command line asks for it without showing it,
or reads it from a file you name, and the app shows dots as you type. Keys, passwords and everything derived from
them are wiped from memory once used, in the memory LimarePDF controls; the crates' internal working state, the
interface library's copies of typed text (egui keeps some, for drawing and undo, until they are replaced or LimarePDF
closes), the terminal and the operating system may keep copies LimarePDF can't reach. In the app a password goes to the
background thread that uses it and is overwritten there; it is never kept for a second try. ID files are
written readable by you only (mode 600, in a folder of mode 700, on Linux and macOS), in one step, and are read back
with the password before they are kept; `limarepdf-cli id list` warns about an ID file other users can read. On Windows the
settings folder is in your own profile. A file being imported can't make LimarePDF work for long: a file asking for more
than 20 million iterations in all, holding more than 256 items, or nested too deeply is refused before the work.

**The trust list** decides whose signatures LimarePDF calls trusted, so anyone who can change `trust.txt` can make LimarePDF
trust any signature. LimarePDF writes it readable and writable by you only (mode 600 on Linux and macOS), replacing it in
one step so it is never half-written, and on Linux and macOS it refuses to use a trust list that other users can
change, saying so (`chmod 600` it to use it again). On Windows the settings folder is in your own profile, which
other users can't change by default. An entry that can't be read, or whose written fingerprint doesn't match its
certificate, is never used, and is kept as written when the list is saved; `limarepdf-cli trust list` shows the problem. The
certificates a document carries never become trusted by being there.

## Troubleshooting

- **Changes listed** on a document you expect to be untouched: someone, or some program, saved it with changes
  after signing. Allowed ones are normal for forms and documents signed by several people; for anything else, save
  the signed version (`--signed-version`) and compare, or ask the sender for the original.
- **"CHANGED … in ways the signer didn't allow"** on a document that Acrobat shows as fine: see the limitations
  above; LimarePDF is stricter where it can't be sure. The list says which change, and the signed version shows what was
  signed.
- **"the later additions are malformed"**: the file was saved by a program that wrote it incorrectly, or tampered
  with. The signed version is still available.
- **"Can't check"**: try another reader, or ask the signer which algorithm they used; see the limitations above.
- **"not confirmed"** (amber in the app) for someone you know: compare the SHA-256 fingerprint in Details or
  `limarepdf-cli verify` with them, then trust them (Trust this signer…, or `limarepdf-cli trust add FILE --signature N`), or trust their
  organisation's authority.
- **"LimarePDF doesn't have the certificate of …"**: the signature doesn't carry its whole chain. Ask the signer's
  organisation for its authority's certificate and add it with `--authority`.
- **"has the same name as … which you trust, but is a different certificate"**: someone used the name of a
  person or authority you trust. Ask them whether they have a new digital ID before trusting it.
- **"… can be changed by other users of this computer, so LimarePDF doesn't use it"** (shown by `limarepdf-cli verify`, and at
  the top of the app's Digital signatures view, Details and Trusted certificates): the trust list's permissions were
  changed; until fixed, nobody is trusted and the app won't change the list. It is plain text: look through it for entries you didn't add, remove them, then `chmod 600` it.
- **A trusted signer shows "NOT TRUSTED"** after their certificate expired: only signatures made while it was valid
  are trusted. Signatures they make with a new ID need that ID trusted too.
- **"the password is wrong, or the file is damaged"** when importing, exporting or opening an ID: PKCS#12 files
  can't tell the two apart. Check the keyboard layout and Caps Lock; a file made without a password takes an empty
  one (press Enter). If the password is right, the file was changed or damaged in transfer.
- **Forgotten password**: there is no way back in, by design. Make a new ID, and send the people who trusted the old
  one your new certificate. A backup copy (`limarepdf-cli id export`) only helps if you know its password.
- **"LimarePDF can't sign with this ID: …"** on import: the reason follows (key too short, certificate not for signing,
  …). Ask whoever issued it for an ID meant for signing documents.
- **"… isn't listed: it isn't a digital ID file LimarePDF wrote"** in `limarepdf-cli id list`: a file was put in the ID folder by
  hand. Move it out and import it with `limarepdf-cli id import`.
- **An expired ID**: LimarePDF keeps it but won't sign with it. Self-made IDs last five years; make a new one and send
  its certificate to the people who trusted the old one.
- **"the digital ID isn't valid until …"**: the ID's certificate starts later than your computer's clock says it
  is now. Check the clock.
- **"a document can be certified only before anyone signs it"**, **"which allows signing only in the signature
  fields it already has"**, **"locked the field … when signing"**: the document's certification or an earlier
  signer's lock doesn't allow what you asked. Sign an existing empty field, or ask the author for a version that
  allows it.
- **"signing now would make …'s signature report changes it doesn't allow"**: the change listed would show as not
  allowed on that earlier signature, so LimarePDF didn't sign.
- **"the file's cross-reference information is damaged"** on a signed document: LimarePDF won't add to a file it had to
  repair, because the earlier signatures would break. Ask the sender for an undamaged copy.
- **"other PDF apps may read the file differently from LimarePDF"** or **"… the version this signature covers
  differently …"**: the file is built so that apps may show different content (see [What signing
  does](#what-signing-does)). Without signatures, LimarePDF writes it out in full before signing; with signatures, LimarePDF
  can't vouch for them or add to the file. Ask the sender for a copy saved normally.
- **"the signed document didn't check correctly"**, **"the saved document didn't check correctly"** or **"the new
  revision didn't read back correctly"**: LimarePDF's check before writing found a problem, and nothing was written.
  Please report it, with the document if you can.
- **"Save changes the signers didn't allow?"** when saving: your changes are ones the signatures will report as not
  allowed (the list says which). Save as a new file to keep the signed original, or undo the changes.
- **"Break the signatures?"** when saving a signed document: LimarePDF can't add your changes after what was signed, for
  the reason it gives (see [Saving a signed document](#saving-a-signed-document-in-detail)). Save as a new file to keep the
  signed original. On the command line the same cases stop with the reason and `--break-signatures` to go ahead.
- **"uses the older mixed (hybrid) layout, and LimarePDF can't add to it reliably"**: the file was saved by a program
  (often an older Acrobat) in the older mixed layout, and what LimarePDF added to it didn't read back correctly, so
  nothing was written. Please report it, with the document if you can; meanwhile ask for a copy saved by a current
  version, or add your changes in another editor.

---

[← Rendering](rendering.md) · [User guide](README.md) · [Licence →](licence.md)
