use super::PatternKind::{Card, Date, Email, Identity, Phone};
use super::*;

/// The texts `patterns` find in `text`.
fn texts(patterns: &[Pattern], text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    find_patterns(patterns, &chars, 0, chars.len())
        .into_iter()
        .map(|(s, e)| chars[s..e].iter().collect())
        .collect()
}

/// The texts of `kind` found in `text`.
fn kind(kind: PatternKind, text: &str) -> Vec<String> {
    texts(&[Pattern::Kind(kind)], text)
}

/// The ranges `patterns` find in `text` from `from` to before `until`.
fn ranges(patterns: &[Pattern], text: &str, from: usize, until: usize) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    find_patterns(patterns, &chars, from, until)
}

/// Each of `samples` is found, alone, in a sentence; none of `misses` finds anything.
fn check(k: PatternKind, samples: &[&str], misses: &[&str]) {
    for sample in samples {
        let text = format!("See {sample}, please.");
        assert_eq!(kind(k, &text), [*sample], "{k:?} in {text:?}");
    }
    for miss in misses {
        assert_eq!(kind(k, miss), Vec::<String>::new(), "{k:?} in {miss:?}");
    }
}

#[test]
fn kinds_have_labels_and_keys() {
    let labels: Vec<&str> = PatternKind::ALL.iter().map(|k| k.label()).collect();
    assert_eq!(
        labels,
        [
            "Phone numbers",
            "Email addresses",
            "Card numbers",
            "Dates",
            "Identity numbers"
        ]
    );
    let keys: Vec<&str> = PatternKind::ALL.iter().map(|k| k.key()).collect();
    assert_eq!(keys, ["phone", "email", "card", "date", "id"]);
    for k in PatternKind::ALL {
        assert_eq!(PatternKind::from_key(k.key()), Some(k));
    }
    assert_eq!(PatternKind::from_key(" ID "), Some(Identity));
    assert_eq!(PatternKind::from_key("phones"), None);
}

#[test]
fn patterns_compare_by_variant_and_source() {
    use std::collections::hash_map::DefaultHasher;
    let hash = |p: &Pattern| {
        let mut hasher = DefaultHasher::new();
        p.hash(&mut hasher);
        hasher.finish()
    };
    let shape = Pattern::shape("###-####").unwrap();
    let expr = Pattern::regex("###-####").unwrap();
    assert_eq!(Pattern::Kind(Phone).source(), "phone");
    assert_eq!(shape.source(), "###-####");
    assert_eq!(expr.source(), "###-####");
    assert_eq!(shape, Pattern::shape("###-####").unwrap());
    assert_ne!(shape, expr);
    assert_ne!(Pattern::Kind(Phone), Pattern::Kind(Card));
    assert_eq!(hash(&shape), hash(&Pattern::shape("###-####").unwrap()));
    assert_ne!(hash(&shape), hash(&expr));
    assert_eq!(hash(&Pattern::Kind(Date)), hash(&Pattern::Kind(Date)));
}

#[test]
fn built_in_expressions_compile() {
    assert!(DATES.is_some() && NAMES.is_some());
    assert_eq!(IDENTITIES.len(), 6);
}

#[test]
fn phones_of_canada_and_the_us() {
    check(
        Phone,
        &[
            "(613) 555-0123",
            "(613)555-0123",
            "613-555-0123",
            "613.555.0123",
            "613 555 0123",
            "+1 613 555 0123",
            "+1-613-555-0123",
            "+1 (613) 555-0123",
            "+16135550123",
            "1-800-555-0199",
            "1 (613) 555-0123",
        ],
        &[
            "6135550123",
            "613-155-0123",
            "113-555-0123",
            "613-555-012",
            "613-555-01234",
            "613/555/0123",
            "x613-555-0123",
            "613-555-0123x",
            "2613-555-0123",
            "+1 613 555 012",
            "+1 113 555 0123",
        ],
    );
    assert_eq!(
        ranges(&[Pattern::Kind(Phone)], "Call (613) 555-0123 now.", 0, 24),
        [(5, 19)]
    );
}

#[test]
fn phones_of_the_uk() {
    check(
        Phone,
        &[
            "020 7946 0958",
            "01632 960961",
            "07700 900123",
            "07700 900 123",
            "(020) 7946 0958",
            "07700900123",
            "+44 20 7946 0958",
            "+44 (0)20 7946 0958",
            "+44 (0) 20 7946 0958",
            "+447700900123",
            "0044 20 7946 0958",
        ],
        &[
            "+44 20 7946 095",
            "+44 (0)20 7946",
            "020 79",
            "0207946095812",
        ],
    );
    // A digit run on is left off, and the number found without it.
    assert_eq!(kind(Phone, "+44 20 7946 0958 1"), ["+44 20 7946 0958"]);
}

#[test]
fn phones_of_france() {
    check(
        Phone,
        &[
            "01 23 45 67 89",
            "01.23.45.67.89",
            "01-23-45-67-89",
            "0123456789",
            "06 12 34 56 78",
            "+33 1 23 45 67 89",
            "+33 (0)1 23 45 67 89",
            "+33 6 12 34 56 78",
        ],
        &[
            "01 23 45 67 8",
            "00 12 34 56 78",
            "+33 1 23 45 67 8",
            "+33 0 23 45 67 89",
        ],
    );
}

#[test]
fn phones_of_germany() {
    check(
        Phone,
        &[
            "030 1234567",
            "030/1234567",
            "030 / 1234567",
            "030-1234567",
            "(030) 12345678",
            "0171 1234567",
            "089 123 456 78",
            "+49 30 1234567",
            "+49 (0)30 1234567",
            "0049 30 1234567",
        ],
        &[
            "030 123",
            "030 1234567890",
            "+49 30 12",
            "030 12/34567",
            "030-12/34567",
        ],
    );
    // An unclosed parenthesis isn't part of the number.
    assert_eq!(kind(Phone, "(030 1234567"), ["030 1234567"]);
}

#[test]
fn phones_of_australia() {
    check(
        Phone,
        &[
            "02 9876 5432",
            "(02) 9876 5432",
            "0412 345 678",
            "+61 2 9876 5432",
            "+61 412 345 678",
            "1300 123 456",
            "1800 123 456",
            "1800 123456",
        ],
        &[
            "1300 123 45",
            "1900 123 456",
            "+61 2 9876 543",
            "1300 12 3456",
        ],
    );
}

#[test]
fn international_phones() {
    check(
        Phone,
        &[
            "+81 3 1234 5678",
            "+353 1 234 5678",
            "+86 10 1234 5678",
            "+7 495 123-45-67",
            "+4930123456",
        ],
        &[
            "+0 123 456 789",
            "+12",
            "+81 3 1234",
            "+1234567890123456",
            "5+81 3 1234 5678",
            "+ 81 3 1234 5678",
            "+81 3 1 2 3 4 5 6",
        ],
    );
}

#[test]
fn a_phone_across_a_line_break_and_soft_hyphens() {
    // The space joins two lines.
    assert_eq!(kind(Phone, "call 613 555\u{20}0123 now"), ["613 555 0123"]);
    let text = "Call 613-555-01\u{ad}23.";
    assert_eq!(ranges(&[Pattern::Kind(Phone)], text, 0, 100), [(5, 18)]);
    // A soft hyphen joins a word: `x613` isn't a number on its own.
    assert!(kind(Phone, "x\u{ad}613-555-0123").is_empty());
}

#[test]
fn emails() {
    check(
        Email,
        &[
            "jean.dupont@example.com",
            "user+tag@mail.example.org",
            "Anna_Lee-2@sub-domain.example.co.uk",
            "MUELLER@EXAMPLE.DE",
            "fran\u{e7}ois@exemple.fr",
            "m\u{fc}ller@b\u{fc}cher.example",
            "a@b.ca",
            "100%@example.net",
        ],
        &[
            "user@localhost",
            "user@example.c",
            "user@example.123",
            "user..name@example.com",
            "a..b@example.com",
            ".user@example.com",
            "user.@example.com",
            "user@-example.com",
            "user@example-.com",
            "user@example..com",
            "user@.example.com",
            "@example.com",
            "user@",
        ],
    );
    assert_eq!(kind(Email, "Write to a@example.com."), ["a@example.com"]);
    assert_eq!(kind(Email, "mailto:info@example.ca"), ["info@example.ca"]);
    assert_eq!(
        kind(Email, "a@example.com,b@example.org"),
        ["a@example.com", "b@example.org"]
    );
    assert_eq!(
        ranges(&[Pattern::Kind(Email)], "Write to a@b.ca now", 0, 19),
        [(9, 15)]
    );
}

#[test]
fn cards() {
    check(
        Card,
        &[
            "4111 1111 1111 1111",
            "4111-1111-1111-1111",
            "4111111111111111",
            "4012 8888 8888 1881",
            "4222222222222",
            "4222 2222 2222 2",
            "4111111111111111110",
            "5555 5555 5555 4444",
            "2221 0000 0000 0009",
            "3782 822463 10005",
            "3714 496353 98431",
            "6011 1111 1111 1117",
            "3056 9309 0259 04",
            "3530 1113 3330 0000",
            "6200 0000 0000 0005",
            "6759 6498 2643 8453",
            "5018000000000009",
        ],
        &[
            "4111 1111 1111 1112",
            "4111-1111 1111-1111",
            "4111  1111 1111 1111",
            "41111111111111111",
            "4111 1111 1111 111",
            "1234 5678 9012 3456",
            "94111111111111111",
            "x4111111111111111",
            "4111111111111111x",
            "41-11-11-11-11-11-11-11",
            "411111111111111111111",
        ],
    );
    assert_eq!(
        kind(Card, "Card 4111 1111 1111 1111, CVV 123"),
        ["4111 1111 1111 1111"]
    );
}

#[test]
fn identity_numbers_of_canada() {
    check(
        Identity,
        &["130 692 544", "130-692-544", "123 456 782"],
        &[
            "130 692 545",
            "046 454 286",
            "1130 692 544",
            "130 692 5441",
            "130-692 544",
            "Order 130692544",
        ],
    );
}

/// Nine digits not spaced or dashed are an identity number only right after its name: an
/// order or account number passing the check isn't one (about 1 in 6 do).
#[test]
fn bare_nine_digits_only_after_a_label() {
    for labelled in [
        "SIN 130692544",
        "SIN: 130692544",
        "S.I.N. 130692544",
        "sin #130692544",
        "NAS n° 130692544",
        "Social Insurance Number: 130692544",
        "Social insurance no. 130692544",
        "Numéro d'assurance sociale : 130692544",
        "numéro d’assurance sociale 130692544",
        "TFN 876543210",
        "Tax file number No. 876543210",
    ] {
        let found = kind(Identity, &format!("Write {labelled} here."));
        let number = &labelled[labelled.len() - 9..];
        assert_eq!(found, [number], "{labelled}");
    }
    for bare in [
        "Order 130692544",
        "SIN 130692545",
        "SIN and order 130692544",
        "SIN, then Order No. 130692544",
        "the SINGLE 130692544",
        "BASIN 130692544",
        "Tax file 876543210",
    ] {
        assert_eq!(kind(Identity, bare), Vec::<String>::new(), "{bare}");
    }
    // The name close before it, within a line or two.
    let far = format!("SIN: {} 130692544", "x".repeat(40));
    assert_eq!(kind(Identity, &far), Vec::<String>::new());
}

#[test]
fn identity_numbers_of_the_us() {
    check(
        Identity,
        &["123-45-6789", "123 45 6789"],
        &[
            "666-12-3456",
            "000-12-3456",
            "900-12-3456",
            "123-00-6789",
            "123-45-0000",
            "123456789",
            "123-45-67890",
        ],
    );
}

#[test]
fn identity_numbers_of_the_uk() {
    check(
        Identity,
        &["AB 12 34 56 C", "AB123456C", "ab123456c", "ZY 98 76 54 D"],
        &[
            "QQ 12 34 56 C",
            "AO 12 34 56 A",
            "GB 12 34 56 A",
            "NK123456A",
            "AB 12 34 56 E",
            "AB 12 34 56",
            "XAB123456C",
            "AB123456CD",
            "Ab123456C",
        ],
    );
}

#[test]
fn identity_numbers_of_france() {
    check(
        Identity,
        &[
            "1 84 12 76 451 089 46",
            "184127645108946",
            "1 85 05 2A 123 456 33",
            "2 90 03 2B 004 012 61",
            "1 55 08 99 123 456 70",
        ],
        &[
            "1 84 12 76 451 089 47",
            "1 85 05 2A 123 456 34",
            "1 95 13 75 116 001 85",
            "1 60 44 75 116 001 65",
            "3 84 12 76 451 089 46",
            "1 84 12 76 451 089 461",
        ],
    );
}

#[test]
fn identity_numbers_of_germany() {
    check(
        Identity,
        &["36 574 261 809", "36574261809", "65929970489"],
        &["36574261808", "12345678903", "06574261809", "365742618091"],
    );
}

#[test]
fn identity_numbers_of_australia() {
    check(
        Identity,
        &["876 543 210", "865 414 088"],
        &["876 543 211", "876-543-210", "000 000 000", "876543210"],
    );
}

#[test]
fn dates_in_figures() {
    check(
        Date,
        &[
            "26/12/2026",
            "12/26/2026",
            "2026-12-26",
            "2026/12/26",
            "26.12.2026",
            "26-12-2026",
            "26/12/26",
            "12-26-26",
            "1/2/2026",
            "01.02.1999",
        ],
        &[
            "32/12/2026",
            "26/13/2026",
            "13/13/2026",
            "26.12.26",
            "1.2.3",
            "3.4.21",
            "10.0.19045",
            "26/12-2026",
            "26/12/3026",
            "26/12/202",
            "126/12/2026",
            "26/12/2026x",
            "v26/12/2026",
            "2026-13-01",
        ],
    );
}

#[test]
fn dates_in_words() {
    check(
        Date,
        &[
            "26 December 2026",
            "December 26, 2026",
            "December 26 2026",
            "Dec. 26, 2026",
            "26 Dec 2026",
            "26th December 2026",
            "December 26th, 2026",
            "Sept. 3, 2026",
            "26 DECEMBER 2026",
            "26 d\u{e9}cembre 2026",
            "1er janvier 2026",
            "26 d\u{e9}c. 2026",
            "3 ao\u{fb}t 2026",
            "26. Dezember 2026",
            "26. Dez. 2026",
            "3. M\u{e4}rz 2026",
            "26 December",
            "December 26",
            "December 2026",
            "d\u{e9}cembre 2026",
            "Dezember 2026",
        ],
        &[
            "December",
            "26",
            "26 Decembers",
            "Mayday 2026",
            "Decembers 2026",
            "26 de 2026",
        ],
    );
    assert_eq!(kind(Date, "32 December 2026"), ["December 2026"]);
    assert_eq!(kind(Date, "It was on 26 Dec."), ["26 Dec"]);
    assert_eq!(
        ranges(&[Pattern::Kind(Date)], "Due on 26 December 2026.", 0, 24),
        [(7, 23)]
    );
}

#[test]
fn overlapping_matches_keep_one() {
    let card = Pattern::Kind(Card);
    let groups = Pattern::regex(r"\d{4}").unwrap();
    assert_eq!(
        ranges(
            &[groups.clone(), card.clone()],
            "4111 1111 1111 1111",
            0,
            19
        ),
        [(0, 19)]
    );
    let all = Pattern::shape("################").unwrap();
    assert_eq!(
        texts(&[all, card, groups], "Pay 4111111111111111 now"),
        ["4111111111111111"]
    );
    // The match starting first is kept, of two starting together the longer.
    let tail = Pattern::shape("###-####").unwrap();
    let head = Pattern::regex("613-555").unwrap();
    let phone = Pattern::Kind(Phone);
    assert_eq!(
        texts(&[tail, head, phone], "613-555-0123"),
        ["613-555-0123"]
    );
    let mixed = [
        Pattern::Kind(Email),
        Pattern::Kind(Date),
        Pattern::Kind(Phone),
    ];
    assert_eq!(
        texts(&mixed, "On 26/12/2026 a@b.ca called 613-555-0123."),
        ["26/12/2026", "a@b.ca", "613-555-0123"]
    );
}

#[test]
fn shapes() {
    let phone = Pattern::shape("###-###-####").unwrap();
    assert_eq!(
        texts(std::slice::from_ref(&phone), "Call 613-555-0123 now"),
        ["613-555-0123"]
    );
    assert!(texts(&[phone], "Call 1613-555-0123 now").is_empty());
    let plate = Pattern::shape("@@-####").unwrap();
    assert_eq!(
        texts(&[plate], "AB-1234, ab-5678, ABC-1234, AB-12345"),
        ["AB-1234", "ab-5678"]
    );
    let order = Pattern::shape(r"\#####").unwrap();
    assert_eq!(texts(&[order], "Order #1234 and 5678"), ["#1234"]);
    let spaced = Pattern::shape("### ###").unwrap();
    assert_eq!(
        texts(&[spaced], "613 555, 613  555, 613\u{20}555"),
        ["613 555", "613  555", "613 555"]
    );
    let either = Pattern::shape("??-??").unwrap();
    assert_eq!(texts(&[either], "a1-b2 and 12-ab"), ["a1-b2", "12-ab"]);
    let labelled = Pattern::shape("ID-###").unwrap();
    assert_eq!(
        texts(&[labelled], "id-123 and Id-456"),
        ["id-123", "Id-456"]
    );
    // A find's last character may be the boundary before the next.
    let bracketed = Pattern::shape("(#)").unwrap();
    assert_eq!(texts(&[bracketed], "(1)(2) x(3)"), ["(1)", "(2)"]);
    let soft = Pattern::shape("####").unwrap();
    assert_eq!(ranges(&[soft], "PIN 12\u{ad}34.", 0, 10), [(4, 9)]);
}

#[test]
fn shapes_refused() {
    let message = |s: &str| Pattern::shape(s).unwrap_err().to_string();
    assert_eq!(message(""), "the shape is empty");
    assert_eq!(message("   "), "the shape is empty");
    assert_eq!(message("abc-def"), "a shape needs at least one #, @ or ?");
    assert_eq!(message(r"\#\@\?"), "a shape needs at least one #, @ or ?");
    assert_eq!(message(&"#".repeat(50_000)), "the shape is too long");
    assert!(Pattern::shape(&"@".repeat(40)).is_ok());
    assert!(Pattern::shape(&"?".repeat(40)).is_ok());
}

#[test]
fn regular_expressions() {
    let plate = Pattern::regex(r"[A-Z]{3}-\d{4}").unwrap();
    assert_eq!(
        texts(std::slice::from_ref(&plate), "Plate ABC-1234."),
        ["ABC-1234"]
    );
    assert!(texts(&[plate], "plate abc-1234").is_empty());
    let folded = Pattern::regex("(?i)abc").unwrap();
    assert_eq!(texts(&[folded], "xABCx"), ["ABC"]);
    let exact = Pattern::regex("abc").unwrap();
    assert!(texts(std::slice::from_ref(&exact), "ABC").is_empty());
    // Characters, not bytes: `é` and `€` take more than one byte each.
    let multibyte = "\u{e9}\u{20ac} abc";
    assert_eq!(
        ranges(std::slice::from_ref(&exact), multibyte, 0, 6),
        [(3, 6)]
    );
    assert_eq!(ranges(&[exact], "\u{e9}ab\u{ad}c", 0, 5), [(1, 5)]);
    for source in [
        r"\b\w+@\w+\.\w{2,}\b",
        r"[A-Z]{2}\d{6}[A-D]",
        r"\d{3}-\d{2}-\d{4}",
    ] {
        assert!(Pattern::regex(source).is_ok(), "{source}");
    }
}

#[test]
fn regular_expressions_refused() {
    let message = |s: &str| Pattern::regex(s).unwrap_err().to_string();
    assert_eq!(
        message("(abc"),
        "the expression can't be read: unclosed group"
    );
    for empty in ["a*", "", "x?", r"\b", "^", "(?m)$", "a|"] {
        assert!(message(empty).contains("nothing at all"), "{empty}");
    }
    assert_eq!(message(r"\w{1000}"), "the expression is too large");
    assert!(Pattern::regex(r"\w{40}").is_ok());
}

#[test]
fn from_and_until() {
    let phone = [Pattern::Kind(Phone)];
    let text = "613-555-0123 and 613-555-0199";
    assert_eq!(ranges(&phone, text, 0, 100), [(0, 12), (17, 29)]);
    assert_eq!(ranges(&phone, text, 0, 17), [(0, 12)]);
    assert_eq!(ranges(&phone, text, 0, 18), [(0, 12), (17, 29)]);
    // A match may end after `until`.
    assert_eq!(ranges(&phone, text, 0, 1), [(0, 12)]);
    assert_eq!(ranges(&phone, text, 1, 100), [(17, 29)]);
    assert_eq!(ranges(&phone, text, 17, 17), []);
    assert_eq!(ranges(&phone, text, 20, 10), []);
    assert_eq!(ranges(&phone, text, 100, 200), []);
    assert_eq!(ranges(&[], text, 0, 100), []);
    // A match just after `from` keeps its boundary before it.
    let all = [
        Pattern::Kind(Date),
        Pattern::Kind(Identity),
        Pattern::Kind(Email),
        Pattern::Kind(Card),
    ];
    let text = "x 26/12/2026 a@b.ca 130 692 544 4111111111111111";
    assert_eq!(
        ranges(&all, text, 2, 100),
        [(2, 12), (13, 19), (20, 31), (32, 48)]
    );
    assert_eq!(ranges(&all, text, 3, 100), [(13, 19), (20, 31), (32, 48)]);
    assert_eq!(ranges(&all, text, 14, 100), [(20, 31), (32, 48)]);
}

#[test]
fn random_texts_keep_the_rules() {
    // Arbitrary text, as fuzzing gives it, made of pieces of the forms looked for: what
    // is found is in order, apart, and starts in `from..until`.
    let pieces = [
        "0", "1", "4111", "613", "555-", "0123", " ", "  ", "-", ".", "/", "(", ")", "+", "@", "a",
        "AB", "example", ".com", "\u{ad}", "\u{e9}", "\u{20ac}", "December", "26", "/12/", "2A",
        "\n", "00", "#", "%",
    ];
    let mut patterns: Vec<Pattern> = PatternKind::ALL.into_iter().map(Pattern::Kind).collect();
    patterns.push(Pattern::regex(r"\d+").unwrap());
    patterns.push(Pattern::shape("## ?@").unwrap());
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..3000 {
        let count = next(24);
        let text: String = (0..count).map(|_| pieces[next(pieces.len())]).collect();
        let chars: Vec<char> = text.chars().collect();
        let (from, until) = (next(chars.len() + 3), next(chars.len() + 3));
        let found = find_patterns(&patterns, &chars, from, until);
        assert!(found.windows(2).all(|w| w[0].1 <= w[1].0), "{text:?}");
        for &(s, e) in &found {
            assert!(
                s >= from && s < until && s < e && e <= chars.len(),
                "{text:?}"
            );
        }
    }
}

#[test]
fn long_adversarial_texts_finish() {
    let mut patterns: Vec<Pattern> = PatternKind::ALL.into_iter().map(Pattern::Kind).collect();
    patterns.push(Pattern::regex(r"\d+-\d+").unwrap());
    patterns.push(Pattern::shape("### @@").unwrap());
    let texts = [
        "1-".repeat(100_000),
        "a@a.".repeat(50_000),
        "a@".repeat(100_000),
        "4111 1111 ".repeat(20_000),
        "613 555 0123 ".repeat(15_000),
        "26/12/".repeat(35_000),
        "+1 (".repeat(50_000),
        "(0)".repeat(70_000),
        "AB 12 ".repeat(35_000),
        "1 84 12 ".repeat(25_000),
        "0".repeat(200_000),
        "1 ".repeat(100_000),
        "130 692 545 ".repeat(17_000),
        format!("{}@example.com", "a".repeat(200_000)),
        "1.".repeat(100_000),
        ". ".repeat(100_000),
        "December 2".repeat(20_000),
        "\u{ad}".repeat(200_000),
    ];
    for text in texts {
        let chars: Vec<char> = text.chars().collect();
        let found = find_patterns(&patterns, &chars, 0, chars.len());
        assert!(found.windows(2).all(|w| w[0].1 <= w[1].0));
    }
}
