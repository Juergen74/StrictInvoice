# Automatic ZUGFeRD resource management: assessment

**Status:** assessment only, of 2026-12-19, revised the same day after the
owner's review (section 0). No Rust source, public API,
dependency, baseline or fixture was changed for it. All runs used scratch
programs and folders outside the repository, against the unchanged crates. No
official schema, Schematron file, code list or invoice example is part of this
document or of the repository.

**Premise (owner, 2026-12-19):** StrictInvoice has no external users and no
compatibility commitments. Existing APIs, configuration formats, ZIP-based
workflows and internal abstractions are not kept only for backward
compatibility. Breaking changes are acceptable where they give a cleaner
design. Validation must stay strictly deterministic and reproducible.

## 0. Review decisions (owner, 2026-12-19)

The direction is approved as the architectural basis, with these corrections,
which the sections below now include:

1. **Licensing is a separate question from the source.** Automatic download
   of the code lists is not treated as legally cleared. FeRD is asked
   explicitly, and the answer and its scope are recorded before any download
   or bundling of code lists is called cleared. The user-supplied FeRD ZIP
   import stays a supported route (sections 3 and 11).
2. **Locking uses an operating-system file lock** that is released when the
   process exits. Recovering abandoned staging folders never depends on a
   lock that cannot be released (section 6.2).
3. **No repair in the MVP.** Installed sets are immutable. Corruption is
   detected and reported, and the remedy is an explicit remove followed by a
   new install. Replacing an existing non-empty folder in one atomic step is
   not portable, so a crash-safe replacement is left to a later milestone
   (section 6).
4. **ZUGFeRD 2.6 is its own validation milestone** (R3). It needs the official
   2.6 package, a byte comparison with phive, the missing functions and a
   Saxon comparison before any 2.6 profile is called fully supported.
5. **Bundling is postponed** until the licensing questions are resolved.
6. **No generalisation in R1.** KoSIT and XRechnung may later use the same
   store, but that is assessed only after ZUGFeRD has proven the design (R5).

Every finding carries one label:

| Label | Meaning |
|---|---|
| **Verified** | Checked byte by byte, or measured with the unchanged StrictInvoice crates |
| **Observed** | Seen on a web page, in a file or in a run, but not checked completely or by a second method |
| **Estimated** | A judgement from the measurements |
| **Unknown** | Not determined; section 11 lists what would determine it |

## 1. Executive summary

- **No official source can be automated.** FeRD publishes each package on a
  web page with a download link that has a session-style hash in it, and FNFE
  asks for an email address. Neither has stable URLs or machine-readable
  release data, and FeRD's 2.5.2 page already says the package is "no longer
  available for download" (Observed). Old versions can therefore disappear
  from the official source, so a local, immutable store is needed for
  reproducibility, not just for convenience.
- **phax/phive-rules is a usable transport, not a trust anchor.** It holds
  ZUGFeRD 2.0.1 to 2.6 under Apache 2.0, at immutable commits and tags
  (Verified). For 2.5.2, its Schematron and code lists are byte-identical to
  the official FeRD package. Its XSDs differ only in file names and the
  matching `schemaLocation` values, and a fixed reverse renaming restores the
  official bytes exactly (Verified, all five profiles). Validation results
  with the files from phive equal those with the FeRD ZIP (Verified, five
  profiles and 25 EN16931 examples).
- **The Maven Central artefacts of phive cannot be used.** The JAR has the
  XSDs, the generated XSLT and the code lists, but no `.sch` file (Verified).
  StrictInvoice compiles Schematron and never runs XSLT. Its `.sch` sources are
  in phive's test resources, reachable as raw files at a pinned commit.
- **ZUGFeRD 2.6 mostly works already.** With the 2.6 files from phive, the
  unchanged engine compiles MINIMUM, BASIC WL, BASIC and EN16931 as `Ready`.
  EXTENDED is `Partial` because `max#1` and `empty#1` are not supported. All
  25 EN16931 examples of 2.5.2 and the 26 EN16931 test files of 2.6 are
  `Valid` (Verified). No Saxon oracle comparison has been done for 2.6 yet.
- **An invoice does not say its ZUGFeRD version.** 2.5.2 and 2.6 use the same
  guideline IDs, so StrictInvoice derives the same profile IDs from both
  (Verified). The resource version must therefore always be chosen
  explicitly. It can never be inferred from the invoice.
- **Recommendation:** a new crate `strictinvoice-resources` with a catalogue
  compiled into each StrictInvoice release. Each entry pins every file of a
  resource set by SHA-256 of the official bytes. It also has a versioned local
  store, verified installation, and an optional `download` feature that
  fetches from phive at a pinned commit. The facade loads only verified
  resource sets from the store. A new upstream release reaches users as a new
  catalogue entry in a StrictInvoice release, never by silent replacement.
  Direct ZIP loading is replaced: a FeRD ZIP can still be imported into the
  store, and is checked against the same catalogue hashes, for offline
  machines, for tests, and as the route that does not depend on how the
  licensing questions are answered.
- **Licensing is not settled for code lists.** FeRD's statement covers schemas
  and Schematron only. Downloading or bundling the code lists is not treated
  as cleared until FeRD answers (section 3).

## 2. Verified findings about the sources

### 2.1 Official FeRD and FNFE distribution

| Aspect | Finding |
|---|---|
| Download | FeRD: one page per version, such as `ferd-net.de/en/downloads/publications/details/zugferd-252-english`. The link is a TYPO3 shop action with `cHash`, not a file URL (Observed). FNFE (`fnfe-mpe.org/factur-x/factur-x_en/`): an email form for each package (Observed) |
| Availability over time | The 2.5.2 page says the package is no longer available for download (Observed) |
| Machine-readable release data | None found: no feed, API, checksum list or signature (Observed) |
| Latest release | ZUGFeRD 2.6 / Factur-X 1.10.0, released 2026-12-08, effective 2027-01-04. The Schematron header states both dates (Verified in the files from phive; Observed on the FNFE page) |
| Licence inside the package | The local `ZUGFeRD_2.5.2_DE.zip` (SHA-256 `4d35c28b486de495b9db58581b1e5b5e38eeaf83b409e813bd8fe1ace7f7d72e`, 348 files) has no licence, readme or notice file (Verified). phive's NOTICE says that only the 2.1 and 2.2 packages state Apache 2.0 in their ReadMe (Observed) |
| Licence on the web | FeRD's [disclaimer and rights of use](https://ferd-net.de/en/ueber-uns/ressourcen-1/veroeffentlichungen/disclaimer-and-rights-of-use-zugferd): "For the use of the ZUGFeRD Technical Artifacts (Schemata and Schematron) the Apache 2.0 license conditions apply". Specification texts need AWV e.V.'s approval to copy. Code lists and examples are not named (Observed) |

**Conclusion:** automated retrieval from FeRD is not technically possible in a
reliable way. Scraping a shop page with a form is also not appropriate.
FeRD stays the authority for *what* the official bytes are, but it cannot be
the transport.

### 2.2 phax/phive-rules

| Aspect | Finding |
|---|---|
| Licence | Apache 2.0 (`LICENSE`, `pom.xml`); author Philip Helger (Verified). 407 of the last 410 commits are his (Verified): one maintainer |
| Versions | `phive-rules-zugferd` has 2.0.1, 2.1, 2.2, 2.3.2, 2.3.3, 2.4, 2.5, 2.5.2, 2.5.2-ph1 and 2.6 (Verified). `-ph1` is a phive-patched EXTENDED and is not official |
| Release organisation | Maven release tags `phive-rules-parent-pom-X.Y.Z`; 2.6 was added on 2026-12-09 and released in 5.1.2. The current tag is 5.1.4 (commit `b90c54d25de0f8377c797f224e3b3ee6b310561b`, 2026-12-17). Maven Central has signed artefacts (`.asc`, `.sha256`) up to 5.1.4 (Verified) |
| Immutable references | Git commits and tags. A raw file at a pinned commit (`raw.githubusercontent.com/phax/phive-rules/<commit>/...`) was fetched with the expected SHA-256 (Verified) |
| Provenance data | `upstream-sources.json` records the upstream version, release and effective date, and the date of the last check. It notes "No public download link - the packages have to be obtained manually". There are no upstream checksums (Verified) |
| Maven JAR | Contains XSD, XSLT, code lists, LICENSE and NOTICE, but **no `.sch`** (Verified, 5.1.4). The NOTICE lists versions up to 2.5.2, not 2.6 (Verified) |

**Layout compared with FeRD (2.5.2, EN16931; the other profiles alike):**

| FeRD ZIP | phive-rules | Bytes |
|---|---|---|
| `Schema/3_Factur-X_1.09.2_EN16931/FACTUR-X_EN16931.sch` | `phive-rules-zugferd/src/test/resources/external/rule-source/2.5.2/FACTUR-X_EN16931.sch` | Identical (Verified, all five) |
| `Schema/3_Factur-X_1.09.2_EN16931/FACTUR-X_EN16931_codedb.xml` | `.../src/main/resources/external/schematron/2.5.2/FACTUR-X_EN16931_codedb.xml` | Identical (Verified, all five) |
| `Schema/3_Factur-X_1.09.2_EN16931/Factur-X_1.09.2_EN16931*.xsd` (4 files) | `.../src/main/resources/external/schemas/2.5.2/en16931/FACTUR-X_EN16931*.xsd` | Renamed. The root XSD and the RABIE XSD have changed `schemaLocation` values. Replacing `FACTUR-X_EN16931` by `Factur-X_1.09.2_EN16931` in names and content gives the official bytes (Verified, all 20 XSDs) |
| `_XSLT_EN16931/FACTUR-X_EN16931.xslt` | `.../schematron/2.5.2/FACTUR-X_EN16931.xslt` | Different: phive regenerates the XSLT. Not needed |
| `.xlsx`, PDF, logos, examples | Not present; phive has its own test files | Not needed |

The files that StrictInvoice needs per version are 30 files of about 2.0 MB
(2.5.2) and 2.1 MB (2.6) (Verified).

### 2.3 Other sources considered

| Source | Why not |
|---|---|
| Maven Central (`com.helger.phive.rules:phive-rules-zugferd`) | No `.sch` files (Verified) |
| Mustang project (`ZUGFeRD/mustangproject`) | Ships 2.6 as XSLT (`xslt/ZF_260/`), and its `.sch` files are named after ZUGFeRD 2.0 (Observed). StrictInvoice never runs XSLT |
| `intragile/einvoicing-rules-facturx` (Packagist) | Schematron compiled to PHP arrays; only 1.09.2 (Observed) |
| CEN `ConnectingEurope/eInvoicing-EN16931` | Different rules from FeRD's EN16931 profile, and no XSD in the release (Verified on 2026-12-19). Already used through KoSIT for XRechnung |

**Primary source recommendation:** use phive-rules as the only download
transport, pinned to one commit per catalogue entry. Use the FeRD package as
the reference that defines the expected hashes. There is no second mirror:
the hashes make the transport replaceable later (section 8) without adding
complexity now.

## 3. Licensing and redistribution

This is a technical reading, not legal advice.

| Material | Licence evidence | Bundle? | Download on demand? |
|---|---|---|---|
| XSD schemas | FeRD web statement: Apache 2.0 (Observed); phive: Apache 2.0 | Yes, with LICENSE and NOTICE | Yes |
| Schematron (`.sch`) | Same | Yes, with LICENSE and NOTICE | Yes |
| Code lists (`*_codedb.xml`) | Not named by FeRD. phive publishes them, but its Apache 2.0 licence does not establish that each upstream file in it is covered | **No** | **Not cleared.** Technically possible, but not called legally cleared until FeRD answers |
| Examples and sample invoices | Not named by FeRD | No | Only for tests, local, never committed (as today) |
| PDFs, spreadsheets, specification text | Copyright AWV e.V.; approval needed | No | No |
| Logos | Separate logo usage rules in the package | No | No |
| phive's own work (renamed XSDs, XSLT, Java) | Apache 2.0, Philip Helger | Not used: the installer restores the official bytes and ignores the XSLT | — |

**Apache 2.0 obligations when bundling** (sections 4a to 4d):

1. Include a copy of the Apache License 2.0.
2. Keep all copyright, patent, trademark and attribution notices in the files.
3. Mark changed files. The recommended design changes no bytes; only the
   folder layout differs, which is not a change to a file.
4. Ship a NOTICE file that names the origin, for example: "ZUGFeRD / Factur-X
   schemas and Schematron by FeRD (AWV e.V.) and FNFE-MPE, Apache License 2.0".
5. Apache 2.0 sits alongside StrictInvoice's MIT licence without conflict,
   because the resources stay separate files.

**Policy until FeRD answers.** The resource source and the licensing policy are
separate questions. Downloading from phive is not "no redistribution" in
practice: StrictInvoice would still be arranging the download and installation
of files whose redistribution rights are unclear. Therefore:

1. Ask FeRD explicitly whether the code lists (and the examples) are covered
   by Apache 2.0, and record the answer, its date and its scope in this
   repository.
2. Until then, no document or release note says that automatic downloading
   or bundling of code lists is legally cleared. The `download` feature (R2)
   can be built and tested, but whether it is offered for code lists depends
   on the answer.
3. The user-supplied FeRD ZIP import stays a supported, first-class route,
   subject to FeRD's terms of use, which the user accepted when downloading.
4. Bundling (optional, postponed) waits for the same answer.

## 4. Recommended architecture

```text
 InvoiceTool / caller
      |  1. choose standard + version (explicit)
      v
 strictinvoice-resources
      catalogue   compiled into the release: sets, files, SHA-256, sources
      store       versioned folders, manifests, verification, locking
      install     from download (feature "download") or from an imported FeRD ZIP
      |  2. verified resource set (bytes + manifest)
      v
 strictinvoice (facade)
      compile + validate, unchanged rules engine
      report.provenance() names the resource set and its hashes
```

- **Network stays out of the engine.** Architecture principle 8 ("no
  network") becomes: "No network access in the validation engine. Network
  access is permitted only in the explicitly enabled resource acquisition
  layer", which is `strictinvoice-resources` with the `download` feature. Section 12 ("downloading packages, and a disk cache" out of scope)
  is replaced.
- **Layering:** `strictinvoice -> strictinvoice-resources ->
  strictinvoice-package -> strictinvoice-xml`. `resources` uses the package
  crate's archive checks for ZIP import and its `Sha256`. `rules` and `xpath`
  stay untouched.
- **New external dependency:** one HTTP client behind the `download` feature
  (Estimated: `ureq` with `rustls`), added to `deny.toml` and `layer-check`.
  No serde, and no directory crate: the manifest is a plain text format
  (section 5), and the store root is given by the caller.
- **The catalogue is code, not data from the network.** A new upstream version
  needs engine work anyway, as 2.6 EXTENDED shows, plus an oracle comparison.
  So a catalogue entry ships with the StrictInvoice release that supports it.
  A remote catalogue would add a signature scheme for no real gain.

## 5. Resource directory and manifest

### 5.1 Store layout

```text
<root>/
  sets/
    zugferd-2.5.2/                 one immutable, complete resource set
      MANIFEST                     written last, then the folder is renamed in
      minimum/  FACTUR-X_MINIMUM.sch  FACTUR-X_MINIMUM_codedb.xml  Factur-X_1.09.2_MINIMUM*.xsd
      basicwl/  ...
      basic/    ...
      en16931/  FACTUR-X_EN16931.sch  FACTUR-X_EN16931_codedb.xml  Factur-X_1.09.2_EN16931*.xsd
      extended/ ...
    zugferd-2.6/
  staging/                         unfinished installs, removable at any time
  lock                             an OS file lock is taken on it; the file itself means nothing
```

- **Root:** given by the caller. A helper suggests the platform default:
  macOS `~/Library/Application Support/StrictInvoice`, Linux
  `$XDG_DATA_HOME/strictinvoice` (else `~/.local/share/strictinvoice`), and
  Windows `%LOCALAPPDATA%\StrictInvoice`. It is a data folder, not a cache
  folder, because operating systems purge caches.
- **Names** are ASCII, short and unique regardless of letter case, so they are
  safe on APFS, NTFS and ext4 and stay far below Windows path limits. File
  names are the official FeRD names.
- A set ID never changes meaning. A corrected upstream file for the same
  version gets a new ID (for example `zugferd-2.5.2+1`), so no installed set
  is ever replaced.

### 5.2 Manifest

The format is plain text that the existing code already uses for the
resource-set hash (`<sha256>  <path>` lines), with a header:

```text
strictinvoice-resource-set 1
id zugferd-2.5.2
standard ZUGFeRD 2.5.2 / Factur-X 1.09.2
effective 2026-09-01
source https://raw.githubusercontent.com/phax/phive-rules/<commit>/
reference FeRD ZUGFeRD_2.5.2_DE.zip sha256 4d35c28b...7d72e
files
ef8c8380b499d1267b2dcf1fa709b45631a77d6d5f220c6cc2ade2fdade59473  en16931/FACTUR-X_EN16931.sch
70339a41d71b02bb97683f8eea04acbd764e077a88a446b32860d89c3351b62f  en16931/FACTUR-X_EN16931_codedb.xml
cb98b34e59398fcd8d48f29963a3fd6f4c49af9a8307569f4a1ced634f1aa885  en16931/Factur-X_1.09.2_EN16931.xsd
...
```

The catalogue holds the same file list and one SHA-256 over it, which is the
set's identity. For every set it also keeps the exact upstream commit, the
source path of each file, the transformation applied (only the fixed XSD
renaming for phive), and the SHA-256 of the official reference ZIP. The manifest on disk is only a copy to help with diagnosis:
verification always compares against the compiled catalogue.

## 6. Update and installation strategy

### 6.1 Lifecycle

1. **Known versions:** the catalogue of the running release (for example
   `zugferd-2.5.2`, `zugferd-2.6`).
2. **Discovery:** offline, by comparing catalogue entries with installed sets
   ("2.6 available, not installed"). Upstream discovery is a maintainer task:
   a scheduled CI job compares phive's `upstream-sources.json` and FeRD's
   pages with the catalogue and opens an issue. Users never see an unvetted
   upstream release.
3. **Download:** only on an explicit request, or when the caller asks to
   validate with a set that is not installed and allows downloading. One
   HTTPS request per file (30 files), with size limits from the catalogue, no
   redirects to other hosts, and `HTTPS_PROXY` honoured.
4. **Verification:** every file must match its catalogue SHA-256 **after** the
   reverse renaming of the XSDs (section 2.2). A mismatch aborts the install.
5. **Installation:** files go into `staging/<random>/`, are read back and
   hashed again, and the manifest is written and flushed. The folder is then
   renamed to `sets/<id>/`, which is atomic on the same file system on all
   three platforms. If the target already exists, it is verified instead and
   the staging folder is deleted.
6. **Use:** `StrictInvoice::open(&store, &SetId)` re-hashes the files (about
   2 MB, Estimated under 10 ms) and compiles them. Corruption is found every
   time, not only at install time.
7. **Preservation:** an installed set is immutable. Nothing changes or removes
   it except an explicit `remove(id)`; there is no repair and no replacement
   in the MVP. Pruning several sets is a later convenience (R4) and never
   runs automatically.

### 6.2 Locking and crash recovery

- **The lock is an operating-system file lock**, not the existence of a file.
  `std::fs::File::lock` and `try_lock` (stable since Rust 1.89, within the
  workspace's 1.95) use `flock` on Unix and `LockFileEx` on Windows. The
  kernel releases the lock when the process exits or crashes, so a crash
  never leaves a lock that the next process cannot take. No dependency is
  needed.
- The `lock` file is created if missing and never deleted. Its presence says
  nothing; only holding the lock does.
- Installing and removing hold the lock exclusively. Opening a set for
  validation takes no lock: installed sets never change, and a set only
  appears in `sets/` through a complete rename.
- **Recovery:** before installing, the process takes the exclusive lock (it
  waits, or with `try_lock` reports busy). Holding it, it knows that no other
  installer is running, so every folder in `staging/` is abandoned and is
  deleted. A process that cannot take the lock leaves `staging/` alone and
  needs nothing from it. Recovery therefore never depends on a lock that
  cannot be released.
- **Limits of OS locks:** they are reliable on local file systems. On network
  file systems (NFS, SMB) the behaviour varies, so the store must be on a
  local disk, which the documentation states. This is checked in the
  platform tests on macOS, Linux and Windows.

### 6.3 Failure handling

**Failure handling:**

| Case | Result |
|---|---|
| Set not installed, download not allowed or offline | Error `ResourcesNotInstalled { id, install_hint }`, naming the set and both ways to install it |
| Interrupted download or crash | Only `staging/` is affected; the next install starts again (files are small, so there is no resume) |
| Hash mismatch on download | Error naming the file, the expected and actual hash, and the source URL; nothing installed |
| Installed file changed or missing | Error `ResourcesCorrupted { id, file }`. The remedy is explicit: `remove(id)`, then install again. No automatic repair in the MVP |
| Interrupted `remove` | `remove` first renames the set out of `sets/` into `staging/` (one rename), then deletes it. A crash leaves either the complete set or an abandoned staging folder, which the next installer deletes |
| Concurrent installs | OS file lock (section 6.2); the second process waits or reports busy |
| Crash while holding the lock | The kernel releases the lock; the next installer deletes the staging folders |
| Unknown set ID | Error listing the catalogue's IDs |

**Discovery is separate from installation, and both are separate from
selection.** Discovery may be automatic. Installation happens only when asked
for or when needed for an explicitly selected version. Selection is always
explicit.

## 7. Version selection and deterministic validation

1. **The caller names the set.** `validate(xml, profile)` runs against a
   `StrictInvoice` opened for exactly one set ID. There is no "latest" alias.
   An application default, such as InvoiceTool's setting, is stored by the
   application, and it changes only by a user or administrator action.
2. **The invoice's declared profile is checked, never used to pick a
   version.** Guideline IDs are the same in 2.5.2 and 2.6, and the profile
   IDs derived from them are the same (Verified). This continues the existing
   rule that the guideline ID is "never used to choose another profile".
3. **Same set, same bytes, same result.** A set's files are fixed by the
   catalogue hash. Installing 2.6 cannot change a result made with 2.5.2.
4. **Offline:** once a set is installed, opening it needs no network. The
   `download` feature is never invoked by `open` or `validate`.
5. **Dates as advice only:** the catalogue knows each set's effective date
   (2.5.2: 2026-09-01; 2.6: 2027-01-04, Verified from the Schematron headers).
   `catalogue.applicable_on(date)` may *suggest* a set for an invoice date, but
   the suggestion is never applied without the caller choosing it.
6. **Reports name the set.** `Provenance` gains the set ID, the catalogue
   hash, the source commit, the FeRD reference hash and the engine version.
   The existing per-file and per-group hashes stay. Install time is left out,
   so that reports stay reproducible.
7. **Engine support is part of the catalogue.** Each entry records the
   expected availability per profile, such as "2.6 EXTENDED: Partial until
   `max#1` and `empty#1` exist". A release whose actual availability differs
   from the recorded one fails its own tests.

## 8. Security, integrity and provenance

- **Trust anchor:** the SHA-256 values compiled into the StrictInvoice
  release, derived from FeRD's official files. GitHub and phive are transport
  only: a compromised or rewritten phive repository leads to a hash mismatch,
  never to different rules.
- **Replaceable transport:** because only hashes count, a caller may configure
  another base URL, such as a company mirror or, later, StrictInvoice's own
  release asset. Nothing else changes.
- **No path comes from the network.** Target paths come from the catalogue;
  bytes are written only to catalogue paths inside staging.
- **Limits:** a maximum size per file from the catalogue, plus the existing
  package limits for ZIP import (entries, depth, expansion, encryption,
  duplicate and case-folded paths).
- **Nothing is executed:** XSLT stays ignored, and Schematron is compiled by
  the engine, as today.
- **HTTPS only**, with the system's or bundled roots (`rustls`); no
  certificate overrides.
- **Single maintainer risk (phive):** mitigated by pinned commits, the hashes,
  the ZIP import path, and possibly an own mirror later, once licensing allows
it.

## 9. Integration with the existing architecture

| Today | Recommendation |
|---|---|
| `StrictInvoice::load_package(path)` / `load_package_bytes` (public) | Removed from the public API. Kept as `#[doc(hidden)]` or behind a `dev` feature for tests and `tools/oracle-compare` |
| `strictinvoice-package` discovery by folder and name heuristics (`zugferd`, `factur-x` in names) | Kept for ZIP import and tests. For store sets, version and provenance come from the catalogue entry instead of names |
| `PackageProvenance.release` as `VersionInfo` from names | Replaced for store sets by the catalogue's set ID; `VersionInfo` evidence stays for imports |
| `load_kosit(configuration, cen, xrechnung)` | Later the same mechanism: set `xrechnung-3.0.2-kosit-2026-08-31` with the three release ZIPs already pinned by URL and hash in `XRECHNUNG_REVIEW.md`. Those sources have stable GitHub release URLs |
| Principle 1: "Official files are data … None is copied into this repository" | Unchanged for the repository. The catalogue holds hashes and paths only |
| Principle 8 and section 12 | Amended as in section 4 |

**New public surface (sketch, names open for review):**

```rust
let store = Store::open(root)?;                       // strictinvoice-resources
let set = SetId::new("zugferd-2.5.2")?;
store.install(&set, &Download::default())?;           // feature "download"
store.import_ferd_zip(&set, "ZUGFeRD_2.5.2_DE.zip")?; // offline alternative
let validator = StrictInvoice::open(&store, &set)?;   // verifies, compiles
let report = validator.validate(xml, &profile_id)?;
report.provenance().resource_set();                   // id, hashes, source
```

**Transition:** no long dual period. The milestone that adds the store also
moves the tests and `oracle-compare` to `import_ferd_zip` or to the dev
loader, and removes the public ZIP loaders in the same release.

## 10. Testing strategy

| Test | Kind |
|---|---|
| Catalogue entries are well-formed; IDs unique; each set hash equals the hash of its file list | Unit, no files |
| Install from a project-written synthetic set through a fake transport trait (in memory) | Fixture |
| Truncated file, wrong hash, 404, oversized file, redirect to another host | Fixture, fake transport |
| Interrupted install: transport fails after N files; staging is cleaned; second install succeeds | Fixture |
| Crash simulation: a staging folder without a manifest is ignored and pruned | Fixture |
| Corrupted installed file (one byte changed, file removed, extra file) gives `ResourcesCorrupted`; `remove` followed by an install restores it | Fixture |
| Lock released on crash: a child process takes the lock and is killed; the parent then takes it and deletes the staging folder | Fixture, all three platforms |
| Interrupted `remove`: crash after the rename leaves no partial set in `sets/` | Fixture |
| Installing a second set leaves the first byte-identical (hash of all files before and after) | Fixture |
| Two threads or processes installing the same set | Fixture |
| Offline: `open` and `validate` with no transport configured | Fixture |
| Reproducibility: golden reports for fixed invoices with set A, then install set B, and compare again | Fixture |
| Platform behaviour: rename-into-place, existing target, path lengths, case-only conflicts, OS locks | Fixture, in the existing Windows, macOS and Linux CI |
| `import_ferd_zip` of the official 2.5.2 ZIP produces exactly the catalogue's set hash | Official test, SKIPPED without the local ZIP (as `official_archive`) |
| Download of `zugferd-2.5.2` from phive at the pinned commit gives the same set hash as the import | Network, `#[ignore]`, scheduled CI job only |
| All catalogue URLs answer with the expected hashes | Network, scheduled CI job only |
| ZUGFeRD 2.6: per-profile availability as recorded; EN16931 test files valid; Saxon comparison with `oracle-compare` | Official or network test plus the dev oracle |

Normal `cargo test` never touches the network. Network tests run in one
scheduled job, whose failure opens an issue and never blocks a pull request.

## 11. Risks and unresolved questions

1. **Code-list licence (Unknown).** FeRD names only schemas and Schematron.
   Ask FeRD whether `*_codedb.xml` and the examples are covered by Apache 2.0,
   and record the answer, its date and its scope. Until then, neither
   automatic download nor bundling of code lists is called legally cleared,
   and the user-supplied ZIP import is the route that does not depend on the
   answer.
2. **phive 2.6 against the official 2.6 package (Unknown).** phive says its
   2.6 is "based on the English rule set". The reference hashes for 2.6 need
   one official download (DE and EN) and a byte comparison, as was done for
   2.5.2.
3. **Transition between 2.5.2 and 2.6 (Unknown).** Whether receivers must
   accept 2.5.2 after 2027-01-04 is a question for FeRD, not the engine.
   InvoiceTool's default should switch by a deliberate decision.
4. **2.6 engine gaps (Verified):** EXTENDED needs `max#1` and `empty#1`.
   EN16931 changes a lot from 2.5.2 to 2.6: 22 IDs removed (`BR-AF-*`,
   `BR-AG-*`, `CII-SR-464`, `CII-SR-471`) and 218 added, mostly 194
   `FX-SCH-R-*` plus `BR-IG-*` and `BR-IP-*` (Verified by ID comparison). No
   Saxon comparison has been done for 2.6 yet.
5. **phive is a one-person project.** Moving to StrictInvoice's own release
   assets is an option for later, once licensing allows it.
6. **phive changes its layout.** This only affects new catalogue entries;
   pinned commits keep working while GitHub keeps them.
7. **HTTP client dependency** (choice to be confirmed in the milestone plan).

## 12. Phased roadmap

One milestone per pull request, each reviewed before the next starts.

| Milestone | Scope |
|---|---|
| **R1** | `strictinvoice-resources` crate; compiled catalogue with `zugferd-2.5.2` only; immutable local store with manifest; OS file lock and staging recovery; verified installation from bytes; `import_ferd_zip`; `remove`; facade `StrictInvoice::open(&store, &set)`; set ID in provenance; public ZIP loaders removed and tests moved; principle 8 and section 12 of ARCHITECTURE.md amended |
| **R2** | Optional `download` feature: pinned phive sources, reverse renaming, hash verification, HTTP size and redirect limits, proxy support; scheduled network test job. Whether it is offered for code lists depends on FeRD's answer (section 3) |
| **R3** | ZUGFeRD 2.6 as a validation milestone: official 2.6 package (DE and EN) compared byte by byte with phive; `max#1` and `empty#1`; Saxon comparison with `oracle-compare`; only then a catalogue entry `zugferd-2.6` with its recorded availability |
| **R4** | Store maintenance: `list`, `verify`, pruning, and, if needed, a crash-safe replacement design for repair |
| **R5** | Assess whether the same mechanism should manage KoSIT and XRechnung resources. No generalisation before then |

**Minimum viable resource management** is R1 and R2. **Subsequent
improvements** are R3 to R5. **Optional application-bundled resources** are
postponed until the licensing questions are resolved: they are a convenience,
not part of the core architecture.

## Sources

- FeRD: [disclaimer and rights of use](https://ferd-net.de/en/ueber-uns/ressourcen-1/veroeffentlichungen/disclaimer-and-rights-of-use-zugferd),
  [ZUGFeRD 2.5.2 download page](https://www.ferd-net.de/en/downloads/publications/details/zugferd-252-english)
- FNFE: [Factur-X page](https://fnfe-mpe.org/factur-x/factur-x_en/)
- [phax/phive-rules](https://github.com/phax/phive-rules), commit
  `b90c54d25de0f8377c797f224e3b3ee6b310561b` (tag `phive-rules-parent-pom-5.1.4`)
- Maven Central: `com.helger.phive.rules:phive-rules-zugferd:5.1.4`
- [ZUGFeRD/mustangproject](https://github.com/ZUGFeRD/mustangproject)
- Local reference: `ZUGFeRD_2.5.2_DE.zip`, SHA-256
  `4d35c28b486de495b9db58581b1e5b5e38eeaf83b409e813bd8fe1ace7f7d72e`
