use notedown_app_model::text::{Handwriting, grouped, one_line};

#[test]
fn a_card_has_two_lines() {
    let text = Handwriting::of_lines("\n one\t line \n\u{202e}\ntwo\nthree");
    assert_eq!(text.as_str(), "one line\ntwo");
}

#[test]
fn a_text_from_outside_is_one_line() {
    for (text, line) in [
        ("Plan", "Plan"),
        ("  Two\n\nraised\t beds \r\n", "Two raised beds"),
        ("a\u{2028}b\u{85}c", "a b c"),
        ("", ""),
        (" \n ", ""),
        // A bell, an escape and the signs that turn the direction.
        ("a\u{7}b\u{1b}c", "abc"),
        ("\u{202e}gnp.exe\u{202c}", "gnp.exe"),
        ("\u{2066}x\u{2069}", "x"),
        // They belong to the letters.
        ("👩\u{200d}🔬", "👩\u{200d}🔬"),
        ("שלום עולם", "שלום עולם"),
        ("Gartenm\u{fc}bel", "Gartenm\u{fc}bel"),
        ("<b>Plan</b>", "<b>Plan</b>"),
    ] {
        assert_eq!(one_line(text, 100), line, "{text:?}");
    }
}

#[test]
fn a_long_text_is_cut() {
    assert_eq!(one_line("abcde", 5), "abcde");
    assert_eq!(one_line("abcde  ", 5), "abcde");
    assert_eq!(one_line("abcdef", 5), "abcde...");
    assert_eq!(one_line("abcd efgh", 5), "abcd...");
    assert_eq!(one_line(&"ä".repeat(1_000_000), 5), "äääää...");
}

#[test]
fn counts_have_a_comma_every_three_digits() {
    for (n, text) in [
        (0, "0"),
        (999, "999"),
        (1_204, "1,204"),
        (1_234_567, "1,234,567"),
    ] {
        assert_eq!(grouped(n), text);
    }
}
