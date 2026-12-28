//! Integration tests use only the public API, as a downstream user would.

#[test]
fn public_api_names_the_crate() {
    assert_eq!(kmodkit::name(), "kmodkit");
}

#[test]
fn public_api_errors_display() {
    use kmodkit::Error;
    for (e, text) in [
        (Error::Truncated("x"), "truncated x"),
        (Error::BadMagic("x"), "bad magic: x"),
        (Error::Invalid("x"), "invalid: x"),
        (Error::TooLarge("x"), "too large: x"),
        (Error::Unsupported("x"), "unsupported: x"),
        (Error::BadLine(3, "x"), "line 3: x"),
        (Error::Decompress("x"), "decompress: x"),
    ] {
        assert_eq!(e.to_string(), text);
    }
}
