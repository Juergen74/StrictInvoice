# StrictInvoice validation requirements

**Status:** measured on 2026-12-16 from the local `ZUGFeRD_2.5.2_DE.zip`
(Factur-X 1.09.2). Sections 1 to 8 cover the five Factur-X profiles only.
Section 9, measured on 2026-12-17, covers how the KoSIT validator applies the
XRechnung configuration to CII invoices.

How to read the labels:

- **Verified** — counted in the package, or observed with Saxon-HE 12.9, Xerces
  (in OpenJDK 21) or libxml2 (`xmllint`).
- **Specified** — taken from the W3C rules for XPath 2.0 and XML Schema, not
  separately observed here. Must be covered by tests.
- **Decision** — how StrictInvoice will behave.

## 1. Profiles and rule files

Verified. Each profile has one Schematron file, one code-list file and four XSD
files in its own folder.

| Profile | Patterns | Rules | Asserts | Reports | `let` | Asserts flagged `warning` |
|---|---|---|---|---|---|---|
| MINIMUM | 5 | 39 | 55 | 11 | 9 | 0 |
| BASIC WL | 47 | 179 | 278 | 59 | 39 | 0 |
| BASIC | 63 | 248 | 385 | 87 | 49 | 1 |
| EN 16931 | 66 | 373 | 433 | 194 | 59 | 4 |
| EXTENDED | 82 | 982 | 943 | 521 | 210 | 22 |

## 2. Schematron

Verified. Used: `schema`, `title`, `ns`, `pattern`, `rule`, `assert`, `report`,
`let` inside rules, and `flag="warning"`. The query binding is `xslt2`. Nothing
else occurs.

Required behaviour:

- **First match wins in each pattern.** The first rule in file order whose
  context matches a node fires for it. Other patterns are independent. One
  pattern in EN 16931 has 308 rules, and 31 groups of them share a path.
- A node matches a context if the context, evaluated as an XSLT match pattern,
  selects it.
- **Contexts select elements only** (section 2.1).
- `let` values are `.` or one attribute. They are in scope for later
  assertions of the same rule.
- An `assert` fails when its test is false. A `report` fails when its test is
  true. All 872 reports have no ID.
- `document()` takes one literal file name. It is resolved when the rules are
  compiled, only inside the loaded package.
- Any other element, attribute or query binding is reported as unsupported.

### 2.1 Node kinds selected by contexts

Verified for every `context` in the five files, by parsing each one and looking
at its last step.

| Profile | Contexts | Last step is an element name | Last step is `*` | Any other kind |
|---|---|---|---|---|
| MINIMUM | 39 | 39 | 0 | 0 |
| BASIC WL | 179 | 179 | 0 | 0 |
| BASIC | 248 | 247 | 1 | 0 |
| EN 16931 | 373 | 372 | 1 | 0 |
| EXTENDED | 982 | 981 | 1 | 0 |
| Total | 1,821 | 1,818 | 3 | 0 |

- Every context is one absolute path that starts with `/` or `//`. There is no
  union, `@` step, `text()`, `node()`, `comment()` or
  `processing-instruction()` outside a predicate, and no kind test inside one.
- On these axes a name or `*` selects elements only.
- The three `*` contexts are the empty-element rule, PEPPOL-EN16931-R008.
- Attributes are tested from their element, for example `test="@schemeID"`, and
  never by a context of their own.
- In all five shipped transforms, rules are offered the document node, elements
  and attributes. Text nodes, comments and processing instructions are never
  visited.

**Decision:** the candidate nodes are the elements of the invoice. A context
that can select another kind is unsupported.

### 2.2 CEN and XRechnung rule files (M14)

Verified on CEN 1.3.16 (`EN16931-CII-validation.sch`) and XRechnung 2.6.0
(`cii/XRechnung-CII-validation.sch`). Beyond the constructs above they use:

| Construct | Behaviour |
|---|---|
| `include` | `href` is relative to the folder of the including file, with `.` and `..`. A URL, an absolute path, a path that leaves the given files, a missing or unreadable file, and a file that includes itself are problems. At most 64 included files. The whole expansion, with every include and abstract pattern, has at most 100,000 elements and 64 levels, counted across files before anything is compiled; past either limit the file is refused as unsupported, so a file that includes another many times cannot make the work grow |
| Rule files in ISO-8859-1 | Read when every byte is ASCII, which reads the same in both encodings: the declaration is blanked and all positions stay. Otherwise refused with the encoding named. Two CEN files are ASCII only |
| `phase`, `active` | Each `active` must name a pattern that is there. Without `defaultPhase`, or with `#ALL`, all patterns are active; a default phase that leaves patterns out is unsupported. Both files have no default phase |
| Abstract patterns, `is-a`, `param` | Compiled once for each instance; an abstract pattern alone is not counted. `$name` is replaced by the parameter's value in contexts, tests, `let` values and message expressions, taking the whole name, so `$a-b` is never read as `$a`. White space around a parameter name is not part of it (CEN has `name="Seller "`). A duplicated parameter is a problem, except the one below |
| CII-SR-282 | Declared twice in the instance `EN16931-CII-Syntax` of `EN16931-CII`. The first declaration is used, as by the KoSIT validator (SchXslt), and recorded as a deviation, not a problem (owner's decision 2 in XRECHNUNG_REVIEW.md, section 9) |
| `let` in the schema and in patterns | Global, as in XSLT: evaluated once per document with the document node as context, each after the variables it uses. A name declared twice and a cycle are problems. A variable without a value leaves open only the checks and placements that use it, directly or through another variable |
| `flag` | None and `fatal` are errors, `warning` a warning, `information` information, which does not make an invoice invalid. Another value is a problem and counts as an error. `flag` on a rule has no effect on the level |
| `value-of`, `name` in messages | Evaluated only for a failure, joined with the text and white space collapsed. `name` without a path gives the context element's name as written. A value that cannot be made leaves the check open |
| Contexts | Relative paths match wherever their first step stands, unions match if any member does, and contexts may use global variables |

Checked offline: after expansion, all 806 CEN checks and all 74 XRechnung checks
equal those in KoSIT's compiled XSLT, by ID, level, context and test, in the
same order, CII-SR-282 included.

Since M15 both files compile without problems (section 2.3 and section 3).

### 2.3 XSLT functions (M15)

Only XRechnung declares functions: 14 `xsl:function` elements in
`cii/XRechnung-CII-validation.sch`, written either as `xsl:function` or as
`function` with XSLT as the default namespace. They are read as follows.

| Point | Behaviour |
|---|---|
| Declaration | Every function is declared before any expression is compiled, so any expression can call any function, also one declared later. The name needs a prefix that is declared by `ns` or on the element; a name and arity declared twice is a problem |
| Reachability | A static graph starts from every rule context, test, message expression and `let`, local or global, and follows calls and references to global variables through function bodies and variables. A function reached only through another function or through a variable counts as reached |
| Reached functions | Compiled, with the global variables in scope for their bodies. A problem in one is reported at its place, and every context, check and variable that reaches it, directly or not, has no answer: a placement or check gap, never no match or passed. The global variables a function uses count as used by every expression that reaches it, for the order of evaluation, for cycles and for gaps |
| Unreached functions | Not compiled, and not a problem whatever they contain. `Schematron::unused_functions()` names them. In XRechnung 2.6.0 these are the 11 PEPPOL helpers `u:gln`, `u:mod11`, `u:mod97-0208`, `u:checkCodiceIPA`, `u:checkCF`, `u:checkCF16`, `u:checkPIVAseIT`, `u:checkPIVA`, `u:addPIVA`, `u:abn` and `u:checkSEOrgnr` |
| Supported content | `xsl:param` with `name` and optional `as`; then `xsl:variable` with `select`, or with instructions, or with text and no `as`; `xsl:sequence` with `select`; `xsl:choose` with `xsl:when` and an optional `xsl:otherwise`. Anything else, such as `xsl:message`, `xsl:if`, a default value of a parameter or another attribute, is unsupported by name |
| Types | `as` may name `xs:string`, `xs:boolean`, `xs:decimal`, `xs:integer` or `xs:double`, with `?`, `*` or `+`. Without `as` any value is accepted. Arguments and results are converted by the function conversion rules of XPath 2.0: atomized, untyped values cast to the type, integers promoted to decimal and decimal to double, and anything else a type error (`XPTY0004`). Another type is unsupported by name |
| Limits | Calls nest at most 32 deep; deeper recursion reaches the limit and is a gap. Each body is evaluated within the same step and item limits as the rest of the invoice. `document()` in a body is unsupported |

Three functions are reached: `xr:checkIBAN`, `u:slack` and `u:decimalOrZero`.
`xr:checkIBAN` also uses the global variable `$XR-IBAN-REGEX` of
`common.sch`. On 1,100 generated values all three give Saxon's result, the
72 dynamic errors included with their codes (section 8).

## 3. XPath features

Verified by parsing all 5,153 expressions with a strict grammar.

| Group | Used |
|---|---|
| Paths | Child and attribute steps, `.`, `..`, `/`, `//`, `*`, one `ancestor::` |
| Predicates | Boolean, and positional with the literal `[1]` |
| Operators | `or`, `and`, `+`, `-`, `*`, `div` |
| General comparisons | `=`, `!=`, `<`, `<=`, `>`, `>=` |
| Value comparisons | `le`, `eq`, `ne`, all in EXTENDED |
| Bindings | `every`, `some`, and `for` with several variables |
| Other | Sequence constructor, empty-argument calls, `cast as xs:boolean`, `xs:decimal()` as a path step |
| Functions | `abs`, `concat`, `contains`, `count`, `document`, `exists`, `false`, `matches`, `normalize-space`, `not`, `number`, `round`, `string-length`, `substring`, `substring-after`, `sum`, `tokenize`, `true`, `upper-case`, `xs:decimal` |

Not used: `if`, `idiv`, `mod`, `to`, unions, `intersect`, `except`,
`instance of`, `castable`, `position()`, `last()`, dates.

**CEN and XRechnung (M15).** A census of every expression of the two CII rule
files (contexts, tests, `let` values, `value-of` selects, and the bodies of
all 14 functions) found these features beyond the table. All are supported:

| Group | Used |
|---|---|
| Paths | `self::`, `preceding-sibling::`, `text()`, prefixed wildcards such as `ram:*` |
| Predicates | `[last()]`, and predicates whose value is computed: a number selects that position, anything else is a condition, decided for each item when evaluated. In contexts too, by sibling position |
| Operators | `if (...) then ... else ...`, `mod`, and `lt`, `gt`, `ge` beside `le`, `eq`, `ne` |
| Functions | `boolean`, `string` with and without an argument, `name` with and without an argument, `starts-with`, `ends-with`, `distinct-values`, `replace` with a literal pattern and a replacement without `$` or `\`, `string-join` with two arguments, `string-to-codepoints`, `substring` with two arguments, `xs:integer`, `matches` with a pattern from a variable, and calls of the XSLT functions of section 2.3 |

`to`, `idiv`, `castable`, `translate`, `reverse` and `xs:string` occur only in
unreached functions, and stay unsupported.

**Decision:** a construct that is not in the table is unsupported, also if it
is close to a used one: `lt`, `gt`, `ge`, unary signs, other axes, node tests
such as `text()`, double literals, comments, a value directly behind `//`, and other argument counts than in
the package, except that `concat` takes any number from two. A type error that
Saxon reports before the run, such as comparing a count with a string, is a
dynamic error here (section 4.9).

## 4. XPath semantics

In the examples, `c` selects two elements (`0.1`, `0.2`), `zz` selects nothing,
`b` is `119.1`, `e` is an empty element. Each result is verified with Saxon
unless marked as specified.

### 4.1 Sequences and cardinality

- Every value is a flat sequence of nodes or typed atomic values. One item and a
  sequence of one item are the same thing.
- Path results are in document order without duplicates (specified).
- Text taken from a node is `xs:untypedAtomic`, not a string. **XSD types are
  never attached to nodes**, because the official run sees untyped input.
- Functions and arithmetic that expect one item raise an error for two:
  `string-length(c)`, `concat('a', c)`, `xs:decimal(c)` and `c - 1` all give
  `XPTY0004`.

### 4.2 Empty sequences

| Expression | Result |
|---|---|
| `xs:decimal(zz)`, `round(zz)`, `abs(zz)`, `zz - 1` | Empty |
| `sum(zz)` | Integer 0 |
| `string-length(zz)` | 0 |
| `normalize-space(zz)`, `upper-case(zz)`, `substring-after(zz, '.')` | Empty string |
| `concat('a', zz, 'b')` | `ab` |
| `number(zz)` | `NaN` |
| `matches(zz, '^$')` | True |
| `zz cast as xs:boolean` | Error `XPTY0004` |
| `every $x in zz satisfies false()` | True |
| `some $x in zz satisfies true()` | False |
| `for $x in zz return true()` | Empty, so the test is false |

The last row matters. EXTENDED starts tests with bindings such as
`for $rate in xs:decimal(ram:RateApplicablePercent)`. Without a rate the
assertion **fails**. It is not skipped.

### 4.3 Effective boolean value of a test

| Value | Result |
|---|---|
| Empty sequence | False |
| First item is a node | True |
| One boolean | Itself |
| One string | False only if empty, so `'false'` is true |
| One number | False if 0 or `NaN` |
| Two or more items starting with an atomic value | Error |

PEPPOL-EN16931-R008 tests the bare word `false`. That is a path to a child
element named `false`, so it is empty and the assertion fails as intended. It
must not be treated as `false()`.

### 4.4 General comparisons

A general comparison is true if **any** pair of items compares as true.

- `c = '0.2'` and `c != '0.2'` are both true, while `not(c = '0.2')` is false.
- With an empty side, both `=` and `!=` are false.

The type of each pair decides how it is compared:

| Pair | Compared as | Example |
|---|---|---|
| Untyped and untyped | String | `1.0` and `1.00` are different |
| Untyped and string | String | ` 5 ` is not equal to `'5'` |
| Untyped and number | Double | ` 5 ` equals `5` |
| Untyped and boolean | Boolean | `true` and `1` equal `true()` |

- A failed conversion is an error: `e = 0` and `'yes'` against `true()` give
  `FORG0001`.
- Strings compare by code point. BR-29 and BR-30 compare two date strings with
  `>=` this way. It works because format 102 is `YYYYMMDD`.
- If one pair is true and another would raise an error, the order of evaluation
  decides. **Decision:** evaluate left to right and stop at the first true pair.

### 4.5 Value comparisons

- Each side must be empty or one item. Two items are an error.
- An empty side gives an empty result, so the test is false.
- Untyped values are treated as **strings**, unlike in a general comparison:
  `b eq 119.1` is an error, and `b eq '119.1'` is true.

### 4.6 Numeric types and promotion

| Operation | Result type |
|---|---|
| Untyped with a number in arithmetic | Double |
| Decimal with integer | Decimal |
| Decimal with double | Double |
| Integer `div` integer | Decimal |
| `sum` of untyped values | Double |
| `sum` of decimals | Decimal |
| `count`, `string-length` | Integer |
| `round`, `abs` | Same type; untyped becomes double |

- `sum(c)` is 0.30000000000000004, and `sum(c/xs:decimal(.))` is 0.3.
- `round` sends halves upwards: 2.5 gives 3, and -2.5 gives -2.
- `1 div 0` is the error `FOAR0001`. `1e0 div 0` is infinity.
- `NaN` is not equal to itself.
- **Decimal division** in Saxon keeps at least 18 fractional digits:
  `100 div 3` gives 18 threes after the point. The exact rule, read from its
  byte code, is `18 + max(0, scale(a) - scale(b))` digits, with halves rounded
  towards zero. The scale of an integer is 0, and a decimal loses its zeros at
  the end first. **Decision:** reproduce this, because the standard leaves it
  open. Not reproduced: if one of two integers is negative or very large, Saxon
  also removes their zeros, which can give one more digit behind the 18th.

### 4.7 Double to decimal

`xs:decimal(xs:double(119.1))` gives exactly
`119.099999999999994315658113919198513031005859375`. The cast keeps the exact
binary value and does **not** round to 119.1. As a result:

- `xs:decimal(xs:double(119.1)) = 119.1` is false.
- Yet `xs:decimal('119.1')` compared with the double 119.1 is equal, because
  that comparison converts to double.

The decimal type must hold 48 or more significant digits. A type limited to
28 digits is ruled out. Conversion from text to double must round correctly.

### 4.8 Reverse axes and predicates

- The package uses `..` and one `ancestor::ram:SellerTradeParty` inside `not()`.
- `[1]` after a step counts per parent. `(path)[1]` counts over the whole
  result. `.//c[1]` can return several nodes, `(.//c)[1]` at most one. Both
  forms occur in the rules.
- On a reverse axis, positions count away from the context node, so
  `ancestor::*[1]` is the parent. A parenthesised path counts in document order,
  so `(ancestor::*)[1]` is the root element.
- A predicate with a numeric value is a position test. Any other value uses its
  effective boolean value. **Decision:** only a literal number is accepted as a
  position. A predicate that could be numeric in another way is unsupported.
- `//x[1]` means `/descendant-or-self::node()/child::x[1]` and must not be
  simplified to `descendant::x[1]`.

### 4.9 Dynamic errors

- A dynamic error makes that one check a gap with the error code. Other checks
  continue. Saxon stops the whole run instead.
- `and` and `or` may be evaluated in either order by the standard.
  **Decision:** left to right, stopping early, the same on every run. Saxon can
  choose another order. If one operand is an error and another is false, it can
  have a result where this gives a gap.
- An empty first operand of an arithmetic operator or value comparison gives an
  empty result, and the second one is not evaluated, as in Saxon.
- Saxon finds the items of a general comparison one by one, and stops at the
  first true pair. Here both sides are complete before the first pair. If a
  later item has an invalid number, this gives a gap where Saxon gives true.
  After a successful XSD stage, there is no such number.
- An error in a rule context gives an undecided placement.
- After a successful XSD stage, amounts and rates are valid decimals, so most
  conversion errors cannot occur. Still possible are two items where one is
  expected, an absent value in `cast as xs:boolean`, and a sequence used as a
  test.

| Case | Code |
|---|---|
| Too many items, or an empty cast | `XPTY0004` |
| Text that cannot be converted | `FORG0001` |
| Undefined effective boolean value | `FORG0006` |
| Division of an integer or decimal by zero | `FOAR0001` |
| `tokenize` pattern that matches an empty string | `FORX0003` |

### 4.10 Other functions

- `string-length` and `substring` count Unicode characters, not bytes.
- `normalize-space` handles only space, tab, CR and LF. A no-break space stays.
- `upper-case` uses the full Unicode mapping: `straße` becomes `STRASSE`.
- `substring('a', 1.25, 1)` is `a`, because the start is rounded to 1. Saxon
  gives an empty string, which is a fault there. The package uses whole numbers.
- Saxon sometimes writes a double with one digit more than needed. It is the same
  number, and the package never writes a double as text.

## 5. Regular expressions

### 5.1 What is used

Verified. **The XSDs contain no `pattern` facet at all.** Regular expressions
occur only in XPath:

| Where | Pattern | Profiles |
|---|---|---|
| `tokenize` | `\s` | BASIC WL, BASIC, EN 16931 |
| `matches`, CII-DT-097 | Date `YYYYMMDD` with surrounding whitespace | EXTENDED |
| `matches`, BR-FXEXT-CII-DT-097a | Date and time `YYYYMMDDhhmm` with surrounding whitespace | EXTENDED |

They need only literals, `^`, `$`, groups, alternatives, simple classes with
ranges, `\s`, `\d`, `{n}` and `*`.

XRechnung (M15) uses `matches` with patterns in global variables (e.g. for
IBAN, e-mail, telephone and URL) and `replace` with `([\s])`. Its patterns also
need `.` (any character except line feed and carriage return), `+`, `?`,
`{n,}`, `{n,m}`, negated classes, a hyphen first or last in a class, and the
escapes `\n`, `\r`, `\t` and single escaped characters. A pattern computed
at run time is translated when it is first used and kept for the invoice; one
outside the subset is a gap, never no match.

### 5.2 Two dialects

| Point | XSD `pattern` facet | XPath `matches()` |
|---|---|---|
| Anchoring | Always the whole value | Anywhere, unless anchored |
| `^` and `$` | Ordinary characters | Start and end of the text |
| Lazy quantifiers, back-references | No | Yes |

### 5.3 Differences from the Rust `regex` crate

| Point | XPath and XSD | Rust `regex` | Handling |
|---|---|---|---|
| `\s` | Space, tab, CR, LF only | Unicode white space, including no-break space | Translate to an explicit class |
| `\d` | Any Unicode decimal digit | The same | Translate to `\p{Nd}`; do not narrow to ASCII |
| `\w` | Everything except punctuation, separators and others | A different set | Unsupported for now |
| `\i`, `\c` | XML name characters | Not available | Unsupported for now |
| Class subtraction | `[a-z-[aeiou]]` | Other syntax | Unsupported for now |
| `\p{IsGreek}` | Unicode block | Script names | Unsupported for now |
| `(?i)`, `\b`, `[[:alpha:]]` | Not valid | Accepted | Reject |
| `&&`, `~~` in a class | Ordinary characters | Set operators | Escape |
| Back-references | XPath allows them | Not available | Unsupported |

Verified with Saxon: a no-break space does not match `\s`, Arabic digits do
match `\d`, and `$` does not match before a final line feed. The handling of every
row is confirmed by tests in `strictinvoice-xpath`.

**Decision:** a small parser for this dialect writes a Rust pattern while it
reads. The accepted subset is too small to need a syntax tree. Source patterns are never passed to `regex`
directly. `^` and `$` become `\A` and `\z`. Anything not listed in 5.1 is
unsupported by name.

## 6. XSD inventory

### 6.1 Constructs

Verified.

| Construct | MINIMUM | BASIC WL | BASIC | EN 16931 | EXTENDED |
|---|---|---|---|---|---|
| `element` | 32 | 97 | 118 | 160 | 280 |
| `complexType` (without a name) | 22 (1) | 43 (2) | 52 (2) | 63 (3) | 85 (3) |
| Empty `complexType` | 1 | 0 | 0 | 0 | 0 |
| `sequence` | 13 | 26 | 34 | 41 | 54 |
| `choice`, one branch each | 1 | 2 | 2 | 3 | 3 |
| `simpleContent` with `extension` | 7 | 15 | 16 | 19 | 28 |
| `simpleType` with `restriction` | 3 | 9 | 9 | 10 | 16 |
| `attribute` | 3 | 4 | 5 | 10 | 12 |
| `maxOccurs="unbounded"` | 0 | 7 | 9 | 12 | 33 |
| `maxOccurs="2"` | 2 | 2 | 2 | 2 | 3 |
| `import` | 5 | 5 | 5 | 5 | 5 |

- The empty type is that of `ApplicableHeaderTradeDelivery` in MINIMUM. Such an
  element may contain comments, but no text, not even white space.
- The only global element is `CrossIndustryInvoice`.
- Occurrence limits are set on elements only, never on groups.
- Not used: `include`, `redefine`, `all`, `any`, `anyAttribute`, `group`,
  `attributeGroup`, `list`, `union`, `complexContent`, `mixed`, `abstract`,
  `nillable`, `ref`, `fixed`, substitution groups, identity constraints and
  annotations.

### 6.2 Facets

**Verified: there are no facets in any of the five profiles.** None of the twelve
kinds occurs: `enumeration`, `pattern`, `length`, `minLength`, `maxLength`,
`whiteSpace`, `totalDigits`, `fractionDigits` and the four bounds.

- Every `restriction` is empty. It renames `xs:token`, or `xs:string` once in
  each profile from BASIC WL upwards.
- Code values, decimal places and lengths are checked only by Schematron.
- **Decision:** facets are unsupported in the first version and make a profile
  `Partial`. The separate CII D22B folder uses some, but no profile refers to it.
- Since M13, `minLength` and `maxLength` are supported on `xs:token` and
  `xs:string`, for the XRechnung schema (section 6.8). Every other facet, and
  these two on any other type, are still unsupported by name.

### 6.3 Built-in types

| Type | Profiles | White space | Accepted text |
|---|---|---|---|
| `xs:token` | All | Collapse | Anything |
| `xs:string` | All | Preserve | Anything |
| `xs:decimal` | All | Collapse | See 6.4 |
| `xs:boolean` | From BASIC WL | Collapse | `true`, `false`, `1`, `0` |
| `xs:base64Binary` | EN 16931, EXTENDED | Collapse | Valid groups and padding |

### 6.4 Lexical rules

Verified by changing one value in an official example. Xerces and libxml2 agree
on every row except the one marked.

| Type | Accepted | Rejected |
|---|---|---|
| Decimal | `5.`, `.5`, `+5`, `005`, `-0`, spaces and line feeds around it, CDATA, a comment inside the number | empty, `.`, `1e3`, `INF`, `NaN`, `5,5`, no-break space, Arabic digits, a child element |
| Decimal with 40 digits | Accepted by Xerces, **rejected by libxml2** | |
| Boolean | `1`, ` true ` | `TRUE`, empty |
| Base64 | Empty, spaces and line feeds inside | Wrong character, wrong padding, unused bits that are not zero |

- White space means only space, tab, CR and LF. A general trim function that
  removes Unicode white space is wrong.
- Decimal text is checked as text. It must not pass through a floating-point
  type. Xerces is right on the 40-digit value, because XSD sets no upper limit.
- The text of an element is the joined text around comments and CDATA.

**Schematron sees the original text, not the XSD value.** Two official results
show why this matters:

- A type code ` 380 ` is valid XSD but fails the code-list rule.
- An indicator of `1` or ` true ` is valid XSD but is reported as not allowed,
  because those rules compare with the text `true` and `false`.

### 6.5 Attributes and instance features

| Case | Required result |
|---|---|
| Undeclared attribute, foreign attribute, `xml:lang` | Violation |
| Missing required attribute | Violation |
| `xsi:schemaLocation`, `xsi:noNamespaceSchemaLocation` | Accepted, never followed |
| Any other name in the `xsi` namespace | Violation |
| `xsi:nil` on these schemas, even `false` | Violation |
| `xsi:type` | Valid in the standard if it fits. **Decision:** a gap in the first version |
| Text in an element that allows only elements | Violation, except white space |
| Comments and processing instructions | Ignored |

EXTENDED declares one attribute default, `listID`. **The default must not be
added to the document**, because the official Schematron run does not see it.

### 6.6 Namespaces and dependencies

Verified. The graph is the same in all five profiles, with no unresolved name
and no reference without an import:

```text
CrossIndustryInvoice  -> QualifiedDataType, UnqualifiedDataType,
                         ReusableAggregateBusinessInformationEntity
ReusableAggregate...  -> QualifiedDataType, UnqualifiedDataType
QualifiedDataType     -> (none)
UnqualifiedDataType   -> (none)
```

- All four use `elementFormDefault="qualified"`. Attributes are unqualified.
- `schemaLocation` is a plain file name in the same folder. Anything that
  leaves the resource group, or is a URL, is refused.
- Prefixes in `type` and `base` are resolved with the namespaces in scope in
  the schema file. Invoice prefixes are irrelevant.

### 6.7 Content models

Children are matched by namespace and name against `sequence` in order. Each
position has one possible element, so no backtracking is needed. **Decision:** an
ambiguous model is unsupported.

After a violation, the next children are matched from the same place on. An
element that fits nowhere behind that place is unexpected, and its inside is
undecided. Xerces reports only the first structural error of each parent, so it
confirms which parents are wrong, but not every child.

### 6.8 CII D16B for XRechnung (M13)

The KoSIT configuration of 2026-08-31 checks CII invoices against the four D16B
files in `resources/cii/16b/xsd`. Before M13 the compiler refused `version` in
all four; without it, 115 problems remained. Counted in those files:

| Construct | Count | Since M13 |
|---|---|---|
| `version` on `xs:schema` | 4 | Accepted as information |
| `fixed` on an attribute of `xs:token` | 51 | Supported |
| `fixed` on an attribute of a token type of the qualified data types | 36 | Supported |
| `minLength` and `maxLength` on a restriction of `xs:token` | 3 each | Supported |
| `xs:anyURI` | 20 attributes | Supported, with an undecided subset |
| `xs:date`, `xs:dateTime` | 1 element each | Supported |

**Verified: the D16B schema now compiles without problems.** The test
`official_d16b` compiles the extracted configuration and validates every
invoice for which KoSIT ran its schema step in the M12 baseline: 56 official
invoices and 13 altered copies, made in memory as `KositRun.java` makes them.
All 69 results equal KoSIT's `val-xsd`, the three altered XSD errors included.
Separately, the test requires that no node of any of the 69 is undecided, also
in the invalid ones. Without `STRICTINVOICE_KOSIT_FOLDER` the test reports
SKIPPED; it also needs the extracted test suite, CEN release and ZUGFeRD
package (`STRICTINVOICE_XRECHNUNG_TESTSUITE_FOLDER`,
`STRICTINVOICE_CEN_CII_FOLDER`, `STRICTINVOICE_ZUGFERD_FOLDER`).

The lexical rules below were measured with Xerces and libxml2 on a schema
written for the purpose. They agree on every row unless one is marked.

**`fixed`.** Only on attributes of `xs:token` or `xs:string` types, compared as
values: a token after collapsing white space, a string exactly.

| Fixed | Accepted | Rejected |
|---|---|---|
| Token `6` | `6`, ` 6 `, no attribute | `06`, `7`, empty |
| String `a b` | `a b`, a tab written literally (the parser makes it a space) | `a  b`, ` a b`, a tab written as `&#9;` |

- `fixed` together with `default`, or a fixed value that does not fit the
  type, is an invalid schema. `fixed` on an element, or on an attribute of
  another type, is unsupported by name.
- A wrong value is reported as `SI-XSD-NOT-FIXED-VALUE`.

**`minLength` and `maxLength`.** The facet value is an `xs:nonNegativeInteger`:
white space around it, an optional `+`, and leading zeros are accepted, and `-0`
is zero, as in Xerces and libxml2. A negative value, an empty one or one that is
not an integer makes the schema invalid. A value beyond the platform's `usize`
is valid XSD but unsupported by name, so nothing it governs can be `Valid`; it
is never clamped. The length is counted in characters after the white space
rule of the type: ` ab ` is a token of 2 characters, `a  b` one of 3. A string
keeps its spaces. A restriction may only narrow the bounds of its base. Three
characters such as `ä€𝄞`, one of them outside the Basic Multilingual Plane, are
accepted by libxml2 and rejected by Xerces (known difference 8).

**`xs:date` and `xs:dateTime`.**

| Accepted | Rejected |
|---|---|
| `2024-01-01`, with `Z`, `+14:00` or `-12:30` | `+14:01`, `+15:00`, `+00:60`, `+1:00` |
| `-0001-01-01`, `10000-01-01` | `0000`, `-0000`, `01000` as year, a leading `+` |
| `2024-02-29`, `2000-02-29`, `-0004-02-29` | `2023-02-29`, `1900-02-29`, `-0005-02-29`, `2024-04-31` |
| `T24:00:00`, `T24:00:00.0`, any number of fraction digits | `T24:00:01`, `T23:59:60`, `T12:00`, `T1:00:00`, `.` with no digit |
| White space around the value: Xerces accepts, **libxml2 rejects** | Lowercase `t` or `z`, a space for `T`, full-width digits |

- Leap years follow the year as written, also when it is negative.
- StrictInvoice accepts white space around a date, as XSD 1.0 and Xerces do.

**`xs:anyURI`.** The two oracles escape what a URI may not contain, such as
spaces and non-ASCII letters, and then disagree on several unusual forms.
StrictInvoice decides only where they agree. The rules were checked on about
8,400 generated values with no contradiction, 2,000 of them held back until
the rules were fixed.

- Valid: the empty value, relative references, `urn:x`, `mailto:a@b`, `a b`,
  `http://host:8080/path?q#f`, `//host/a`, `http:///`.
- Invalid: `%` not followed by two hex digits, more than one `#`, a scheme that
  does not start with a letter or holds other characters than letters, digits,
  `+`, `-` and `.`, and brackets in a path that has no scheme or follows an
  authority.
- **Undecided:** a user (`@`) in the authority, a port that is not one to five
  digits, brackets in the authority, nothing after the scheme (`http:`), `//`
  alone, and brackets in a query, a fragment, or after a scheme without `//`.
- An undecided value is never reported as a violation. Its node counts as
  undecided with the reason `Value`, so the invoice cannot be `Valid`.

## 7. Code lists

Verified. Form: `codedb/cl[@id]/enumeration[@value]`.

| Profile | Lists | Values |
|---|---|---|
| MINIMUM | 8 | 1,095 |
| BASIC WL | 21 | 2,218 |
| BASIC | 25 | 4,820 |
| EN 16931 | 33 | 5,835 |
| EXTENDED | 53 | 8,491 |

- List numbers are local to a file. Every list is used, and none is missing.
- Comparison is exact text, with no trimming and no case change.
- An index may speed this up, but must give the same result as the expression.

## 8. Comparison oracles

Used only in development and private tests, never at runtime.

| Oracle | For | Note |
|---|---|---|
| Saxon-HE 12.9 with the packaged XSLT | Schematron results, fired rules | The tests in each `.sch` and its XSLT are identical apart from white space |
| Saxon-HE 12.9 alone | XPath probes | Uses XPath 2.0 mode |
| Xerces in OpenJDK | XSD, main | |
| libxml2 | XSD, second opinion | Limits the length of decimals |
| KoSIT validator 1.6.3 with the XRechnung configuration of 2026-08-31 | XRechnung scenarios, levels, acceptance | Section 9 |
| Saxon-HE 12.9 with the compiled XSLT of the XRechnung Schematron release 2.6.0 | The reached XSLT functions (M15) | A stylesheet written for the comparison imports the release's XSLT and calls each function on 1,100 generated values; `oracle-compare functions-record`. The test `official_functions` adds a pattern with the same calls to the rule file in memory |

Known differences, by decision:

1. StrictInvoice does not run Schematron after an XSD failure. The oracle does.
   Compare Schematron results only on schema-valid invoices.
2. StrictInvoice turns a dynamic error into one gap. Saxon stops. An error in a
   context leaves the pattern undecided for that element only.
3. StrictInvoice follows the namespace standard and refuses names such as `:a`
   and processing instruction targets with a colon. Xerces accepts them.
4. An element with a simple value that contains another element gives one
   violation here. Xerces can also report the text around that element. In an
   element of an empty type it is the reverse.
5. StrictInvoice leaves an element with `xsi:type` undecided. Xerces follows the
   type.
6. One element may appear twice in a content model under two names of the same
   built-in type. Xerces refuses such a schema. The result is the same for both
   names, and no official schema does this.
7. StrictInvoice accepts the name characters of XML 1.0, fifth edition. Xerces
   follows an older edition and refuses some of them.
8. `minLength` and `maxLength` count characters, as the standard says and
   libxml2 does. Xerces counts UTF-16 units, so a character outside the Basic
   Multilingual Plane counts twice there. No D16B length is affected by an
   official example: the restricted types are unit codes.
9. White space around an `xs:date` or `xs:dateTime` is accepted, as the
   standard and Xerces do. libxml2 rejects it.

All 57 Factur-X examples pass their XSD and have no error-level failure. X10 and
X15 each raise the warning BR-FXEXT-E-08rev.

## 9. XRechnung with the KoSIT validator

**Status:** observed on 2026-12-17 with the KoSIT validator 1.6.3 and the
XRechnung configuration of 2026-08-31 (CEN CII 1.3.16, XRechnung Schematron
2.6.0). The files and their SHA-256 are in
[XRECHNUNG_REVIEW.md](XRECHNUNG_REVIEW.md), section 2; the XRechnung test suite
of 2026-08-31 was added for this, with SHA-256
`1e81ef7563e0fa04c0e0b0631318a7e0843a3c0beb57d83ef95ac0c4a095e3d7`. Nothing of
these files is in the repository.

`oracle-compare kosit-record` runs the validator through its Java API on 84
invoices: the 41 CII instances of the test suite, the 15 CII examples of CEN
1.3.16, the four XRechnung examples of ZUGFeRD 2.5.2, and 24 altered copies of
test suite invoice 01.01a, made in memory. It writes the compact baseline
[`kosit-xrechnung-2026-08-31.tsv`](../tools/oracle-compare/baseline/kosit-xrechnung-2026-08-31.tsv):
for each invoice its guideline IDs, the scenarios whose match is true, the
selected scenario or none, the steps with their `valid` flag, processing errors,
the counts after the overrides, each step's counts before the overrides as the
report's overview table shows them, the assessment and the recommendation of
the API; for each message its code with the level before and after the
overrides. A match that cannot be evaluated is recorded as `6:error`. `kosit-check` and the
test `kosit_baseline` run it again and fail on any difference, or if one of the
claims below no longer holds. The claims are also checked against the recorded
file by an ordinary unit test.

Every claim below is **Verified** with the validator unless it says otherwise.
The IDs are those the tool reports.

| ID | Semantics |
|---|---|
| K0 | Not a semantic claim, but a check of the corpus: exactly 41 test suite, 15 CEN, 4 ZUGFeRD and 24 altered invoices, 84 in all, with unique labels, and all 41 test suite invoices accepted |
| K1 | All 11 scenarios are tried; their order does not matter. A scenario is selected only if exactly one match is true. Two true matches (CIUS and Extension, or CIUS and plain EN 16931) select none. The tool counts a match that could not be evaluated as not true, and keeps it visible in the baseline |
| K2 | Without a selected scenario only the XML step runs and the invoice is rejected. Seen for unknown IDs, an older XRechnung ID (`xrechnung_2.1`, `_2.3`), a Factur-X ID, an empty ID, another root namespace and two true matches |
| K3 | A document that is not well-formed fails the XML step, has no scenario, and is rejected |
| K4 | The scenario is chosen before the XSD runs. After an XSD error no Schematron step runs, and the invoice is rejected |
| K5 | A dynamic error in a Schematron step (seen: `normalize-space` on two guideline IDs, in the CEN rules) is reported only as a processing error. The step stays `valid="true"` without messages, the later XRechnung step still runs, the report says reject, and the Java API gives `UNDEFINED`. Otherwise the API follows the report |
| K6 | With a scenario and no processing error the invoice is accepted if and only if no message has the level `error` after the overrides. Warnings and information alone are accepted |
| K7 | The overrides are those of the selected scenario, by message code. The report keeps the original level on each message (`fatal` appears as `error`) and shows the level after the overrides in its table of messages; the tool checks that both agree with the configuration, and that the counts after the overrides are those of the messages. The report's overview table, present only when there are messages, counts each step's messages by their level **before** the overrides; the tool extracts it and checks it against the original levels. The sentence above that table uses the same counts; it was only inspected, not extracted |
| K8 | The `valid` flag of a Schematron step is false if and only if a message has the level `error` or `warning` before the overrides. It does not decide acceptance (K6) |
| K9 | The match compares each text node of the guideline ID with the expected string. CDATA and a character reference match; a comment inside the ID splits it and does not match; spaces around it do not match |

Observed outcomes:

- All 41 CII instances of the test suite are accepted: 39 CIUS, one Extension,
  one CVD.
- 12 CEN examples select plain EN 16931 and are accepted. Three carry an old
  ZUGFeRD 1 ID, match no scenario and are rejected.
- Three ZUGFeRD XRechnung examples are rejected only because CII-SR-465, a
  warning in CEN, is raised to an error by the configuration. The fourth carries
  the ID of XRechnung 2.1 and matches no scenario.
- Overrides seen: CII-SR-465 raised to error; CII-SR-475, CII-SR-476, BR-CL-10,
  BR-CL-13 and BR-CL-21 lowered to information.

Not observed, and therefore **Specified** from the validator's code at most:

- A match expression that raises an error. The validator logs it and counts the
  scenario as not matching. None of the 84 invoices causes one; the tool would
  record it as `6:error`.
- A dynamic error in the XRechnung Schematron step. Seen since in altered
  copies (section 9.2): KoSIT behaves as in K5, and drops all messages of that
  step.
- The UBL scenarios. They are out of scope.

### 9.1 StrictInvoice against the baseline (M16)

`official_kosit` validates all 84 invoices with `validate_scenario` and compares
the matched and the selected scenario, the findings by step, ID, level before
and after the overrides and count, and the acceptance: `Valid` for KoSIT's
accept. 80 are equal. The known differences:

| Difference | Invoices | Why |
|---|---|---|
| Schema finding IDs | 3 (`xsd-*` copies) | StrictInvoice gives its own IDs such as `SI-XSD-UNEXPECTED-ELEMENT`, KoSIT the parser's codes. The number of findings must be equal: 5, 5 and 1. One exception, for `xsd-amount-with-comma` only: Xerces reports its one invalid amount twice, as `cvc-datatype-valid.1.2.1` and again as `cvc-complex-type.2.2` for the element's content, and StrictInvoice once. Those two messages count as one finding only for that invoice, and only if KoSIT's schema messages are exactly those two, once each, at error level. The baseline has no locations, so this is not a general rule for Xerces's messages: anywhere else, and for any other set of messages, every message counts |
| Dynamic error (K5) | 1 (`guideline-two-unknown-then-cius`) | KoSIT drops all messages of the CEN step and rejects with `UNDEFINED`. StrictInvoice makes the one failing check a gap, keeps the step's other results (CII-SR-009 and CII-SR-010 fail), and is `Invalid`. Accepted only in exactly this form: one dynamic error, in step `val-sch.1`, rule file `cen/schematron/EN16931-CII-validation.sch`, check BR-01, code `XPTY0004`, no other gap, KoSIT without a message of that step, and every other step equal. Any other or further dynamic error fails the test |

The not-well-formed invoice compares by its XML step only, since KoSIT names
the parser's error code.

### 9.2 StrictInvoice against KoSIT on altered copies (M17)

`oracle-compare kosit-altered` and the test `kosit_end_to_end` run KoSIT and
StrictInvoice on the 60 official CII invoices of K0 and 32,172 altered copies
of them, made in memory as in M9: elements and attributes removed, repeated,
changed and added, values taken from the tests of both rule files, the
guideline ID switched between the scenarios, tax categories exchanged, schema
elements added in small and full form, and random combinations that still fit
the schema. No copy is written to disk.

| Selected scenario | Copies | Accepted by KoSIT |
|---|---|---|
| none | 4,436 | 0 |
| EN16931 (CII) | 10,445 | 4,213 |
| EN16931 XRechnung (CII) | 9,223 | 1,076 |
| EN16931 XRechnung CVD (CII) | 4,034 | 5 |
| EN16931 XRechnung Extension (CII) | 4,094 | 360 |

For each copy the test compares the true matches and the selected scenario,
whether the XML step failed, the schema step, every message of the two
Schematron steps by step, ID, level before and after the overrides and
location, and acceptance: `Valid` exactly where KoSIT accepts, and never
`Incomplete` or a gap where KoSIT has a complete result. 796 of the 880 check
IDs fail in at least one copy where both completed; the other 84 are listed in
[`kosit-coverage.tsv`](../tools/oracle-compare/baseline/kosit-coverage.tsv), and
the test fails if that list changes.

The known differences:

| Difference | Copies | How it is compared |
|---|---|---|
| Dynamic errors | 29 checks, 1,014 times | KoSIT stops the step as in K5. StrictInvoice makes the check a gap and is never `Valid`; KoSIT must have no message in that step, and every other step must be equal. All 29 are `XPTY0004`: a test that expects one item meets two, for example two specification IDs or two tax totals in one currency. 24 are in the CEN step, 5 in the XRechnung step. They are listed by step, check and count in [`kosit-known-differences.tsv`](../tools/oracle-compare/baseline/kosit-known-differences.tsv), and the test fails if a line is missing, added or has another count. A dynamic error where KoSIT does not stop the step is a difference, and fails the test, until it has been assessed on its own; none was seen (owner's decision on M17) |
| Number of schema findings | 888 compared by outcome only, 111 of them with another number | For every copy the schema step must have the same outcome, invalid or not, and the acceptance must be equal. The number of findings is compared too, unless KoSIT's messages for that copy have the code `cvc-complex-type.2.4.a` or `cvc-complex-type.2.4.d`, matched exactly: an element where the schema does not allow it. After such an error Xerces still checks the content of the element it did not expect, and StrictInvoice does not. The exemption is for that copy only, and only for these two codes; any other recovery of Xerces would need its own assessment (owner's decision on M17). The copies whose numbers differ are listed by `kosit-altered`, with both numbers, and counted by the test; they are shown, not judged. Where the number is compared (1,437 copies): Xerces reports an invalid value twice at one line and column, as `cvc-datatype-valid.*` and again as `cvc-complex-type.2.2` or `cvc-type.3.1.3`. Only such a verified pair, exactly one of each at one place, counts as one finding |

There is no other difference. A difference in any message, scenario or
acceptance fails the test.
