[User guide](README.md) › Everyday tasks

# Password protection

Protect a document with a password, open a protected one, save it, sign it, or take the protection off. Saving a
protected document you opened removes its protection, unless you set it again before saving. Signing it with a
digital ID keeps the protection, and so does saving it once it is signed
([Sign a protected document](#sign-a-protected-document)).

## Protect a document

1. Choose **Protect > Passwords** (or ☰ > Protect > Password security…). **Password security** opens in the
   inspector.
2. Tick **Protect with passwords when saving**.
3. Type an **Open** password, which is needed to open the document, a **Permissions** password, which is needed to
   change what others may do with it, or both. Without a Permissions password, LimarePDF writes a long random one
   in its place, which it neither shows nor keeps: no password then changes what is allowed, and the Open password
   only opens the document. Type one if you will want to change the permissions in another app later.
4. Choose the **Encryption**: 256-bit AES (the default) unless an old PDF reader needs another. Under **Allow**,
   untick what others may not do.
5. Press **Apply**, then close the tool with the × at the top of the inspector, and save. Save As (Ctrl+Shift+S)
   keeps the original unprotected.

The passwords take effect when you save. If you save without pressing Apply, saving applies what you set first, and
until then the document counts as changed, so closing it asks whether to save. Applying them can be undone with
Ctrl+Z, like any other change. With
nothing selected, the inspector's **Security** line says how the document will be saved: None, Open password or
Permissions password; for a protected document you opened, Removed on save, until you set a password again, or
Kept on save once it is digitally signed. While
passwords are set, the status bar says **Will be encrypted on save**.

The encryptions are RC4 40-bit and 128-bit (both weak, for old readers only), and AES 128-bit and 256-bit. What
others may be allowed to do: printing, high-resolution printing, modifying, copying content, commenting, filling
form fields and page assembly. These permissions rely on the reader honouring them: other apps may ignore them.

## Open a protected document

Opening a document with an open password asks for it: type it and press Enter (or **Open**). A wrong password asks
again. Opening several protected documents at once asks for each in turn, and **Cancel** leaves only that one
unopened. A document with only a permissions password opens without asking, as it does in other readers, and a
notice says it has one.

**Insert PDF pages…** and **Append PDFs…** ask for a protected file's password in the same way: **Add pages** adds
its pages, **Skip this file** goes on without it, and **Cancel** adds nothing
([Organising pages](organising-pages.md#add-pages-and-merge-documents)).

## Save a protected document and keep it protected

A protected document you open is saved **without** its protection unless you set it again: LimarePDF doesn't write
its passwords or its permissions back. A notice says so when it opens, and with nothing selected the inspector's
**Security** line says **Removed on save**. A digitally signed one is the exception: it keeps its protection when
saved ([Sign a protected document](#sign-a-protected-document)). To keep any other protected:

1. Choose **Protect > Passwords**, or press **Password security** in the notice. Password security starts empty:
   the document's old settings aren't filled in.
2. Tick **Protect with passwords when saving**, type the passwords (the old ones or new ones), choose the
   encryption, and untick under **Allow** what others may not do.
3. Press **Apply**, then save (saving also applies them if you don't press Apply).

**Save** writes over the file, protected only if you set it again. **Save As** writes a new file the same way and
leaves the original file as it was, still protected. Once saved, the document is no longer protected in its tab
either: the notice goes, the Security line says None, and signing it adds no protection back.

## Sign a protected document

[Signing](signatures.md#sign-with-a-digital-id) a password-protected document keeps its protection: the signed file
opens with the same passwords, and keeps the same permissions. Changes made before signing go into the signed file
with the signature. Each save after that adds your changes after what was signed, so the signatures stay valid and
the protection stays too; the notice and the **Security** line (**Kept on save**) say so. Only writing the whole
file again, which breaks the signatures, removes the protection; LimarePDF asks first, and says so.

The document's permissions apply to signing as Acrobat reads them: signing one of its empty signature fields needs
filling in form fields (or commenting) allowed, and a new signature box, or certifying it, needs modifying allowed
as well. When they don't allow what you chose, LimarePDF asks for the document's **Permissions password** before
the signing window opens: it lifts the permissions, and is asked for once. The signed file keeps them, for others.

While a password set in Password security waits to apply when you save, signing is refused, saying why: signing
writes the document with the protection its file already has, so the signed file wouldn't have the new password. To
sign with it, save the document, reload it (☰ > Reload from disk), and sign it; to sign without it, take the
password off first.

## Take the protection off

Open the document with its password, and save it: saving removes the protection unless you set it again in Password
security. A notice says so when such a document opens. Save As instead keeps the protected original. A digitally
signed document keeps its protection when saved, as its changes are added after what was signed.

## Things to know

- Password-protected documents get no [recovery copies](gui.md#recovery-copies), and neither does a document you
  add a protected document's pages to.
- Digital signatures keep a password-protected document's protection, but aren't added to one set to get a password
  when saved ([Sign a protected document](#sign-a-protected-document)).
- A digitally signed document that you set a password on can be saved only by writing the whole file, which breaks
  its signatures; LimarePDF asks first ([Saving a signed document](signatures.md#saving-a-signed-document)). One
  protected already keeps its protection and its signatures when saved.
- Certificate encryption is not supported.
- On the command line: `limarepdf-cli encrypt` and `limarepdf-cli decrypt` (see
  [Properties and security](cli.md#properties-and-security)). Every other command writes its output without a
  password, even from a protected input, except `limarepdf-cli sign` and changes to a signed protected input,
  which keep its protection.

## How this was tested

Every cipher is round-trip tested: encrypted, then opened by LimarePDF's document library and its renderer. Files
from the current version have also been checked in poppler (pdftoppm) and Ghostscript. Documents protected without
a Permissions password are read by qpdf with each cipher: the empty password doesn't open one that has an Open
password, and the Open password, or none where there is none, opens it as a user's, not the owner's. Protected
documents, made by LimarePDF and by qpdf with each cipher, with an Open password and with only a Permissions
password, were signed, signed again and saved with a comment: poppler's pdfsig finds every signature valid, qpdf
finds the same protection and no errors and reads the comment, and OpenSSL checks the signature.

---

[← Export and printing](export-and-printing.md) · [User guide](README.md) · [Redaction →](redaction.md)
