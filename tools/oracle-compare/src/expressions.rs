//! What the function oracle and the test `official_functions` of
//! `strictinvoice-rules` share. That test compiles this file itself, through
//! `#[path]`, because a dependency on this tool would break the layering; so
//! this file holds plain constants and uses nothing else.

/// Each function, with the expression that calls it on the values of a case,
/// which are its `v` children.
pub const EXPRESSIONS: [(&str, &str); 3] = [
    ("iban", "string(xr:checkIBAN(string(v)))"),
    ("slack", "string(u:slack(v[1], v[2], v[3]))"),
    ("zero", "string(u:decimalOrZero(v))"),
];

/// Cases of each function, as the generator makes them.
pub const CASES: [(&str, usize); 3] = [("iban", 640), ("slack", 400), ("zero", 60)];
