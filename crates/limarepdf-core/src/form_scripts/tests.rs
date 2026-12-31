use super::*;

fn stmt(js: &str) -> Option<Stmt> {
    statement(js).ok().flatten()
}

fn format(js: &str) -> Option<Format> {
    read_format(&stmt(js)?)
}

fn keystroke(js: &str) -> Option<Keystroke> {
    read_keystroke(&stmt(js)?)
}

fn scripts(f: &str, k: &str, v: &str) -> FieldScripts {
    FieldScripts {
        format: (!f.is_empty()).then(|| format(f).expect(f)),
        keystroke: (!k.is_empty()).then(|| keystroke(k).expect(k)),
        validate: (!v.is_empty()).then(|| read_validate(&stmt(v).expect(v)).expect(v)),
        calculate: None,
        unread: Vec::new(),
    }
}

fn shown(f: &str, value: &str) -> String {
    format(f).expect(f).shown(value).text
}

#[test]
fn standard_calls_are_read_as_the_survey_found_them() {
    let number = |dec, sep, neg, currency: &str, before| {
        Some(Format::Number(NumberFormat {
            decimals: dec,
            sep,
            neg,
            currency: currency.into(),
            before,
        }))
    };
    assert_eq!(
        format("AFNumber_Format(2, 0, 0, 0, \"\", true);"),
        number(2, 0, 0, "", true)
    );
    // A JavaScript escape for the dollar sign, as BC's forms write it.
    assert_eq!(
        format("AFNumber_Format(2, 0, 0, 0, \"\\u0024 \", true);"),
        number(2, 0, 0, "$ ", true)
    );
    assert_eq!(
        format("AFNumber_Format(2,0,2,0,'\\x24',false)"),
        number(2, 0, 2, "$", false)
    );
    assert_eq!(
        format("  // total\r\n AFNumber_Format(0, 1, 0, 0, \"\", true) ;; "),
        number(0, 1, 0, "", true)
    );
    assert_eq!(
        format("AFDate_FormatEx(\"yyyy/mm/dd\");"),
        Some(Format::Date("yyyy/mm/dd".into()))
    );
    assert_eq!(
        format("AFDate_Format(11)"),
        Some(Format::Date("mmmm d, yyyy".into()))
    );
    assert_eq!(
        format("AFTime_Format(1)"),
        Some(Format::Date("h:MM tt".into()))
    );
    assert_eq!(
        format("AFSpecial_Format(2);"),
        Some(Format::Special(Special::Phone))
    );
    assert_eq!(
        format("AFPercent_Format(2, 1, false)"),
        Some(Format::Percent {
            decimals: 2,
            sep: 1,
            before: false
        })
    );
    assert_eq!(
        format("event.value=event.value.toUpperCase()"),
        Some(Format::Upper)
    );
    assert_eq!(
        keystroke("event.change=event.change.toUpperCase();"),
        Some(Keystroke::Upper { whole: false })
    );
    assert_eq!(
        keystroke("event.value = event.value.toUpperCase();"),
        Some(Keystroke::Upper { whole: true })
    );
    assert_eq!(
        keystroke("AFNumber_Keystroke(2, 2, 0, 0, \"\", true);"),
        Some(Keystroke::Number { comma: true })
    );
    assert_eq!(
        keystroke("AFDate_KeystrokeEx(\"mmddyyyy\");"),
        Some(Keystroke::Date("mmddyyyy".into()))
    );
    assert_eq!(
        keystroke("AFSpecial_KeystrokeEx(\"999-AAA\")"),
        Some(Keystroke::Mask("999-AAA".into()))
    );
    assert_eq!(
        read_validate(&stmt("AFRange_Validate(true, 1, true, 31);").unwrap()),
        Some(Validate::Range {
            min: Some(1.0),
            max: Some(31.0)
        })
    );
    assert_eq!(
        read_validate(&stmt("AFRange_Validate(false, 0, true, -2.5)").unwrap()),
        Some(Validate::Range {
            min: None,
            max: Some(-2.5)
        })
    );
}

#[test]
fn other_scripts_are_not_read() {
    for js in [
        "Limitnum();",
        "AFNumber_Format(x, 0, 0, 0, \"\", true);",
        "AFNumber_Format(2, 0, 0, 0, \"\");",
        "AFNumber_Format(2, 0, 7, 0, \"\", true);",
        "AFNumber_Format(2.5, 0, 0, 0, \"\", true);",
        "AFNumber_Format(2, 0, 0, 0, \"\", true); app.alert(1);",
        "AFNumber_Format(2, 0, 0, 0, \"\", true,);",
        "AFNumber_Format(2, 0, 0, 0, \"unended, true);",
        "AFNumber_Format(010, 0, 0, 0, \"\", true);",
        "AFDate_FormatEx(\"yyyy\" + \"/mm\");",
        "AFSpecial_Format(4);",
        "AFDate_Format(14);",
        "event.value = event.change.toUpperCase();",
        "event.change = event.change.toLowerCase();",
        "if (event.value) AFNumber_Format(2, 0, 0, 0, \"\", true);",
        "/* never ends",
    ] {
        assert_eq!(format(js), None, "{js}");
        assert_eq!(keystroke(js), None, "{js}");
    }
    // Nothing to run: no script at all.
    for js in ["", "  \r\n", ";", "// nothing\n/* here */ ;"] {
        assert_eq!(statement(js), Ok(None), "{js:?}");
    }
}

#[test]
fn string_escapes_are_read_as_javascript_reads_them() {
    let s = |js: &str| match tokens(js).as_deref() {
        Some([Token::Str(s)]) => Some(s.clone()),
        _ => None,
    };
    assert_eq!(s("\"\\u20ac\\u0024\"").as_deref(), Some("€$"));
    assert_eq!(s(r#""\u{1F600}""#).as_deref(), Some("😀"));
    assert_eq!(s(r#""😀""#).as_deref(), Some("😀"));
    assert_eq!(s(r#""\uD83D""#).as_deref(), Some("\u{fffd}"));
    assert_eq!(
        s(r#"'it\'s \"x\" \\ \t'"#).as_deref(),
        Some("it's \"x\" \\ \t")
    );
    assert_eq!(s("\"a\\\r\nb\""), Some("ab".into()));
    assert_eq!(s(r#""\0""#).as_deref(), Some("\0"));
    assert_eq!(s(r#""\01""#), None);
    assert_eq!(s(r#""\u12""#), None);
    assert_eq!(s("\"line\nbreak\""), None);
}

/// pdf.js's tests' expected strings (`scripting_spec.js`, AFNumber_Format, AFPercent_Format
/// and util.printf), and JavaScript's rounding of ties up.
#[test]
fn numbers_are_shown_as_acrobat_shows_them() {
    assert_eq!(
        shown("AFNumber_Format(2, 0, 0, 0, \"€\", false)", "0"),
        "0.00€"
    );
    assert_eq!(
        shown("AFNumber_Format(2, 0, 0, 0, \"€\", false)", "123456.789"),
        "123,456.79€"
    );
    assert_eq!(
        shown("AFNumber_Format(1, 3, 0, 0, \"$\", true)", "223456.789"),
        "$223456,8"
    );
    let red = format("AFNumber_Format(2, 0, 1, 0, \"€\", false)").unwrap();
    assert_eq!(
        red.shown("-323456.789"),
        Formatted {
            text: "323,456.79€".into(),
            red: true
        }
    );
    assert!(!red.shown("5").red);
    assert_eq!(
        shown("AFNumber_Format(2, 0, 2, 0, \"€\", false)", "-423456.789"),
        "(423,456.79€)"
    );
    let both = format("AFNumber_Format(2, 0, 3, 0, \"€\", false)").unwrap();
    assert_eq!(
        both.shown("-52345.678"),
        Formatted {
            text: "(52,345.68€)".into(),
            red: true
        }
    );
    assert_eq!(shown("AFPercent_Format(2, 1, false)", "0.456789"), "45.68%");
    assert_eq!(shown("AFPercent_Format(2, 1, true)", "0.456789"), "%45.68");
    // util.printf's: rounding, signs below 1, and each separator style.
    assert_eq!(number_text(1234567.89123, 3, 0), "1,234,567.891");
    assert_eq!(number_text(-12.34567, 2, 0), "-12.35");
    assert_eq!(number_text(4.95, 0, 0), "5");
    assert_eq!(number_text(4.49, 0, 0), "4");
    assert_eq!(number_text(-4.95, 0, 0), "-5");
    assert_eq!(number_text(-4.49, 0, 0), "-4");
    assert_eq!(number_text(-0.5, 2, 0), "-0.50");
    assert_eq!(number_text(-0.996, 2, 0), "-1.00");
    assert_eq!(number_text(999.996, 2, 0), "1,000.00");
    assert_eq!(number_text(1234567.5, 2, 2), "1.234.567,50");
    assert_eq!(number_text(1234567.5, 2, 4), "1'234'567.50");
    // Ties go up, as toFixed takes the larger: 0.125 is exactly a tie; 1.005 is below one.
    assert_eq!(number_text(0.125, 2, 0), "0.13");
    assert_eq!(number_text(2.5, 0, 0), "3");
    assert_eq!(number_text(-2.5, 0, 0), "-3");
    assert_eq!(number_text(1.005, 2, 0), "1.00");
    assert_eq!(number_text(0.045, 2, 0), "0.04");
    // The survey's shapes.
    let dollars = "AFNumber_Format(2, 0, 0, 0, \"\\u0024 \", true);";
    assert_eq!(shown(dollars, "1234.5"), "$ 1,234.50");
    assert_eq!(shown(dollars, "-7"), "-$ 7.00");
    assert_eq!(
        shown("AFNumber_Format(0, 1, 0, 0, \"\", true)", "1234.5"),
        "1235"
    );
    // Empty stays empty; what isn't a number is shown as it is.
    assert_eq!(shown(dollars, ""), "");
    assert_eq!(shown(dollars, "n/a"), "n/a");
    assert_eq!(shown(dollars, "1,234.56"), "1,234.56");
    assert_eq!(shown(dollars, " 12,5 "), "$ 12.50");
}

#[test]
fn numbers_are_read_and_written_as_javascript_does() {
    assert_eq!(plain_number("12"), Some(12.0));
    assert_eq!(plain_number(" -0.5 "), Some(-0.5));
    assert_eq!(plain_number(".5"), Some(0.5));
    assert_eq!(plain_number("5."), Some(5.0));
    assert_eq!(plain_number("1e3"), Some(1000.0));
    assert_eq!(plain_number("12,5"), Some(12.5));
    for no in [
        "", "-", ".", "1e", "12abc", "1.2.3", "Infinity", "NaN", "1e999", "0x10",
    ] {
        assert_eq!(plain_number(no), None, "{no}");
    }
    assert_eq!(js_number(1234.5), "1234.5");
    assert_eq!(js_number(-0.0), "0");
    assert_eq!(js_number(0.1 + 0.2), "0.30000000000000004");
    assert_eq!(js_number(1e21), "1e+21");
    assert_eq!(js_number(1.5e-7), "1.5e-7");
    assert_eq!(js_number(123456789012345680000.0), "123456789012345680000");
    assert_eq!(js_number(1e-6), "0.000001");
    assert_eq!(js_number(-4.3383261561393734e-7), "-4.3383261561393734e-7");
    // Of two shortest as close, the even one, as node writes them (Rust takes the other).
    assert_eq!(js_number(0.028154373168945313), "0.028154373168945312");
    assert_eq!(js_number(1416206359863.2813), "1416206359863.2812");
}

#[test]
fn number_fields_take_digits_one_mark_and_a_sign() {
    let dot = scripts("", "AFNumber_Keystroke(2, 0, 0, 0, \"\", true);", "");
    for ok in ["", "1", "-", "+1", "12.", ".5", "-1.25", " 12 "] {
        assert_eq!(dot.typing("", ok), Ok(ok.to_string()), "{ok:?}");
    }
    for no in ["a", "1a", "1.2.3", "1,2", "--1", "1-", "1 2"] {
        assert_eq!(
            dot.typing("", no),
            Err("takes a number, such as 1234.56".into()),
            "{no:?}"
        );
    }
    // Kept: a whole number; the value as typed.
    assert_eq!(dot.entered("12."), Ok("12.".into()));
    assert_eq!(
        dot.entered("-"),
        Err("takes a number, such as 1234.56".into())
    );
    assert_eq!(
        dot.entered("."),
        Err("takes a number, such as 1234.56".into())
    );
    assert_eq!(dot.entered(""), Ok("".into()));
    // pdf.js's test: 123s456.789 refused.
    assert!(dot.entered("123s456.789").is_err());
    assert_eq!(dot.entered("123456.789"), Ok("123456.789".into()));
    // A decimal comma: typed with a comma, kept with a point, and a point taken too.
    let comma = scripts("", "AFNumber_Keystroke(2, 2, 0, 0, \"\", true);", "");
    assert!(comma.typing("", "1,5").is_ok());
    assert!(comma.typing("", "1.5").is_err());
    assert_eq!(comma.entered("1234,5"), Ok("1234.5".into()));
    assert_eq!(comma.entered("1234,"), Ok("1234".into()));
    assert_eq!(comma.entered(",5"), Ok("0.5".into()));
    assert_eq!(comma.entered("1234.5"), Ok("1234.5".into()));
    assert_eq!(comma.entered("+0012,500"), Ok("12.5".into()));
    assert_eq!(
        comma.entered("1.234,5"),
        Err("takes a number, such as 1234,56".into())
    );
    // Where JavaScript would write an exponent, or can't hold the number, the digits typed
    // (the fuzzer found an exponent the field then refused).
    let big = "888888888888888888888888888888";
    assert_eq!(comma.entered(big), Ok(big.into()));
    assert_eq!(comma.entered(&format!("+00{big},000")), Ok(big.into()));
    assert_eq!(comma.entered("-,0000001"), Ok("-0.0000001".into()));
    let huge = "9".repeat(400);
    assert_eq!(comma.entered(&huge), Ok(huge.clone()));
}

#[test]
fn ranges_are_checked_on_numbers_kept() {
    let day = scripts(
        "",
        "AFNumber_Keystroke(0, 0, 0, 0, \"\", true);",
        "AFRange_Validate(true, 1, true, 31);",
    );
    assert_eq!(day.entered("31"), Ok("31".into()));
    assert_eq!(day.entered("32"), Err("takes a number from 1 to 31".into()));
    assert_eq!(day.entered("0"), Err("takes a number from 1 to 31".into()));
    assert_eq!(day.entered(""), Ok("".into()));
    // What isn't a number is refused naming the range, typed or kept.
    assert_eq!(
        day.typing("4", "4a"),
        Err("takes a number from 1 to 31".into())
    );
    assert_eq!(day.entered("4a"), Err("takes a number from 1 to 31".into()));
    // pdf.js's test: 12 refused in [123, 456]; 321 kept.
    let r = scripts("", "", "AFRange_Validate(true, 123, true, 456);");
    assert!(r.entered("12").is_err());
    assert_eq!(r.entered("321"), Ok("321".into()));
    // Text that isn't a number isn't checked.
    assert_eq!(r.entered("n/a"), Ok("n/a".into()));
    let min = scripts("", "", "AFRange_Validate(true, 2000, false, 0);");
    assert_eq!(
        min.entered("1999"),
        Err("takes a number of at least 2000".into())
    );
    let max = scripts("", "", "AFRange_Validate(false, 0, true, 2.5);");
    assert_eq!(
        max.entered("3"),
        Err("takes a number of at most 2.5".into())
    );
}

#[test]
fn dates_are_shown_in_their_format() {
    let at = |y: i32, m: u32, d: u32| When {
        year: y,
        month: m - 1,
        day: d,
        hours: 0,
        minutes: 0,
        seconds: 0,
    };
    // util.printd's tests: 15 April 2007, 03:14:15.
    let april = When {
        hours: 3,
        minutes: 14,
        seconds: 15,
        ..at(2007, 4, 15)
    };
    assert_eq!(print_date("mmmm mmm mm m", &april), "April Apr 04 4");
    assert_eq!(print_date("dddd ddd dd d", &april), "Sunday Sun 15 15");
    assert_eq!(
        print_date("m/d/yy h:MM:ss tt", &april),
        "4/15/07 3:14:15 am"
    );
    assert_eq!(
        print_date("yyyy.mm.dd HH:MM:ss", &april),
        "2007.04.15 03:14:15"
    );
    assert_eq!(print_date("\\m mm \\d dd \\\\ é", &april), "m 04 d 15 \\ é");
    // AFDate_Format(0) and (12) on that date.
    assert_eq!(print_date(DATE_FORMATS[0], &april), "4/15");
    assert_eq!(print_date(DATE_FORMATS[12], &april), "4/15/07 3:14 am");
    // pdf.js's AFDate_FormatEx("mm.dd.yyyy") tests.
    let f = "AFDate_FormatEx(\"mm.dd.yyyy\")";
    assert_eq!(shown(f, "12.06.2023"), "12.06.2023");
    assert_eq!(shown(f, "12.06.202"), "12.06.0202");
    assert_eq!(shown(f, "02.06.2023"), "02.06.2023");
    assert_eq!(shown(f, "2.6.2023"), "02.06.2023");
    // The survey's formats, from what people type.
    let ymd = "AFDate_FormatEx(\"yyyy/mm/dd\");";
    assert_eq!(shown(ymd, "2026/12/09"), "2026/12/09");
    assert_eq!(shown(ymd, "2026-12-9"), "2026/12/09");
    assert_eq!(shown(ymd, "20261209"), "2026/12/09");
    assert_eq!(shown(ymd, "Dec 9 2026"), "2026/12/09");
    assert_eq!(
        shown("AFDate_FormatEx(\"mmddyyyy\");", "12/9/2026"),
        "12092026"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"mmddyyyy\");", "12092026"),
        "12092026"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"dd-mmm-yyyy\");", "9/12/2026"),
        "09-Dec-2026"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"dd-mmm-yyyy\");", "09-dec-2026"),
        "09-Dec-2026"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"yyyy-mmm-dd\");", "2026 12 9"),
        "2026-Dec-09"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"mmmm d, yyyy\");", "december 9, 2026"),
        "December 9, 2026"
    );
    assert_eq!(
        shown("AFDate_FormatEx(\"mm/dd/yyyy\");", "2026-12-09"),
        "12/09/2026"
    );
    // A date that doesn't exist, or text, is shown as it is.
    assert_eq!(shown(ymd, "2026/02/31"), "2026/02/31");
    assert_eq!(shown(ymd, "soon"), "soon");
    // Two-digit years: below 50 this century (util.scand's tests).
    let year = |f: &str, t: &str| parse_date(f, t, 2026).map(|w| w.year);
    assert_eq!(year("mm/dd/yy", "01/02/00"), Some(2000));
    assert_eq!(year("mm/dd/yy", "01/02/49"), Some(2049));
    assert_eq!(year("mm/dd/yy", "01/02/50"), Some(1950));
    assert_eq!(year("mm/dd/yy", "1/2/99"), Some(1999));
    assert_eq!(year("mm/dd/yy", "01-02-50"), Some(1950));
    assert_eq!(year("mm/dd/yyyy", "1/2/2050"), Some(2050));
    // Read from its numbers, at noon as pdf.js has it (util.scand's test).
    let noon = |y, m, d| {
        Some(When {
            hours: 12,
            ..at(y, m, d)
        })
    };
    assert_eq!(
        parse_date("mmddyyyy", "07a15b2007", 2026),
        noon(2007, 7, 15)
    );
    // A missing year is this one; only the year may be missing.
    assert_eq!(parse_date("mm/dd/yyyy", "3/4", 2026), noon(2026, 3, 4));
    assert_eq!(parse_date("mm/dd/yyyy", "3", 2026), None);
    assert_eq!(parse_date("mm/yyyy", "Dec 2026", 2026), noon(2026, 12, 1));
    let hours = |t: &str| parse_date("h:MM tt", t, 2026).map(|w| w.hours);
    assert_eq!(hours("3:30 pm"), Some(15));
    assert_eq!(hours("9:15 PM"), Some(21));
    assert_eq!(hours("12:00 am"), Some(0));
    assert_eq!(hours("3:30"), Some(3));
}

/// A format whose tokens each read one digit or two, against digits that fit it in
/// millions of ways and a last character that doesn't: each end is tried once, not once
/// for every reading that leads to it.
#[test]
fn a_date_with_many_readings_is_matched_in_steps_of_its_size() {
    let steps = |tokens: usize, digits: usize| {
        let parts = parts(&format!("{}x", "dH".repeat(tokens / 2)));
        let text: Vec<char> = format!("{}y", "1".repeat(digits)).chars().collect();
        let mut dead = Dead::new(parts.len(), text.len());
        let read = match_parts(&parts, &text, Read::default(), &mut dead);
        assert!(read.is_none());
        dead.tried
    };
    // 24 tokens read 36 digits in 2,704,156 ways: 24,509,874 steps before.
    let tried = steps(24, 36);
    assert!(tried <= 25 * 38, "{tried}");
    // As long as a script can make a format (4,096 bytes).
    let tried = steps(4_094, 6_000);
    assert!(tried <= 4_095 * 6_002, "{tried}");
    // What is read is what was read before: the longer reading of each token first.
    assert_eq!(
        parse_date("dH", "123", 2026).map(|w| (w.day, w.hours)),
        Some((12, 3))
    );
    assert_eq!(parse_date("dHx", "123y", 2026), None);
    let long = "dH".repeat(2_047);
    let read = parse_date(&long, &"1".repeat(6_000), 2026);
    assert_eq!(read.map(|w| (w.day, w.hours)), Some((1, 1)));
    assert_eq!(parse_date(&long, &"1".repeat(9_000), 2026), None);
}

#[test]
fn dates_are_checked_when_kept() {
    let ymd = scripts(
        "AFDate_FormatEx(\"yyyy/mm/dd\")",
        "AFDate_KeystrokeEx(\"yyyy/mm/dd\")",
        "",
    );
    // Anything while typing.
    assert_eq!(ymd.typing("", "20x"), Ok("20x".into()));
    assert_eq!(ymd.entered("2026-12-9"), Ok("2026-12-9".into()));
    assert_eq!(ymd.entered(""), Ok("".into()));
    for no in ["2026/02/31", "2026/13/01", "tomorrow", "2026"] {
        let why = ymd.entered(no).unwrap_err();
        assert!(
            why.starts_with("takes a date written as yyyy/mm/dd, such as "),
            "{why}"
        );
    }
    let time = scripts("", "AFTime_Keystroke(0)", "");
    assert!(time
        .entered("25:00")
        .unwrap_err()
        .starts_with("takes a time written as HH:MM"));
    assert_eq!(time.entered("14:30"), Ok("14:30".into()));
}

#[test]
fn special_formats_follow_their_patterns() {
    assert_eq!(
        printx("9 (999) 999-9999", "aaa14159697489zzz"),
        "1 (415) 969-7489"
    );
    assert_eq!(printx(">AAA<A", "abCD"), "ABCd");
    assert_eq!(printx("\\9 999", "12"), "9 12");
    assert_eq!(
        shown("AFSpecial_Format(2);", "5551234567"),
        "(555) 123-4567"
    );
    assert_eq!(shown("AFSpecial_Format(2);", "123 4567"), "123-4567");
    assert_eq!(shown("AFSpecial_Format(0);", "12345"), "12345");
    assert_eq!(shown("AFSpecial_Format(1);", "123456789"), "12345-6789");
    assert_eq!(shown("AFSpecial_Format(3);", "123456789"), "123-45-6789");
    // pdf.js's keystroke tests: a ZIP code takes digits, then no more than 5.
    let zip = scripts("", "AFSpecial_Keystroke(0)", "");
    let mut typed = String::new();
    for c in "12345".chars() {
        let next = format!("{typed}{c}");
        typed = zip.typing(&typed, &next).unwrap();
    }
    assert!(zip.typing(&typed, "12345A").is_err());
    assert!(zip.typing(&typed, "123456").is_err());
    assert!(zip.typing("", "A").is_err());
    assert_eq!(zip.entered("1234"), Err(special_said(Special::Zip)));
    // A phone number: long or short, with or without its brackets and dashes.
    let phone = scripts("", "AFSpecial_Keystroke(2)", "");
    for each in [
        "(123) 456-7890",
        "1234567890",
        "123-456-7890",
        "123-4567",
        "1234567",
    ] {
        let mut typed = String::new();
        for c in each.chars() {
            let next = format!("{typed}{c}");
            typed = phone
                .typing(&typed, &next)
                .unwrap_or_else(|e| panic!("{next}: {e}"));
        }
        assert!(
            phone.typing(&typed, &format!("{typed}A")).is_err(),
            "{each}"
        );
        assert_eq!(phone.entered(each), Ok(each.to_string()), "{each}");
    }
    assert!(phone.entered("12345").is_err());
    // pdf.js's AFSpecial_KeystrokeEx("9AXO") test.
    let mask = scripts("", "AFSpecial_KeystrokeEx(\"9AXO\")", "");
    assert!(mask.typing("", "3").is_ok());
    assert!(mask.typing("3", "3F").is_ok());
    assert!(mask.typing("3F", "3F?").is_ok());
    assert!(mask.typing("3F?", "3F?@").is_err());
    assert_eq!(mask.entered("3F?0"), Ok("3F?0".into()));
    assert!(mask.entered("3F?").is_err());
}

#[test]
fn capitals_are_typed_or_kept() {
    let change = scripts("", "event.change=event.change.toUpperCase();", "");
    assert_eq!(change.typing("ab", "abc"), Ok("abC".into()));
    assert_eq!(change.typing("Ab", "Axyb"), Ok("AXYb".into()));
    assert_eq!(change.typing("abc", "ac"), Ok("ac".into()));
    assert_eq!(change.typing("", "straße"), Ok("STRASSE".into()));
    assert_eq!(change.entered("v8z 1a1"), Ok("V8Z 1A1".into()));
    let whole = scripts("", "event.value=event.value.toUpperCase();", "");
    assert_eq!(whole.typing("ab", "abc"), Ok("abc".into()));
    assert_eq!(whole.entered("abc"), Ok("ABC".into()));
    assert_eq!(shown("event.value=event.value.toUpperCase()", "abc"), "ABC");
}

/// What a field keeps is taken again as it is: the app checks typing before it is kept,
/// and core checks it again as it fills the field.
#[test]
fn a_value_kept_is_taken_again() {
    let all = [
        scripts(
            "AFNumber_Format(2, 2, 0, 0, \"\", true)",
            "AFNumber_Keystroke(2, 2, 0, 0, \"\", true)",
            "",
        ),
        scripts(
            "AFDate_FormatEx(\"yyyy/mm/dd\")",
            "AFDate_KeystrokeEx(\"yyyy/mm/dd\")",
            "",
        ),
        scripts("AFSpecial_Format(2)", "AFSpecial_Keystroke(2)", ""),
        scripts("", "event.change=event.change.toUpperCase();", ""),
        scripts(
            "",
            "AFNumber_Keystroke(0, 0, 0, 0, \"\", true)",
            "AFRange_Validate(true, 1, true, 31)",
        ),
    ];
    for s in &all {
        for typed in [
            "1234,5",
            "2026-12-9",
            "(555) 123-4567",
            "abc",
            "17",
            "",
            "x",
            "888888888888888888888888888888",
            "-,0000001",
        ] {
            if let Ok(kept) = s.entered(typed) {
                assert_eq!(s.entered(&kept), Ok(kept.clone()), "{s:?} {typed}");
            }
        }
    }
}

/// What the inspector says a field shows and takes.
#[test]
fn what_a_field_shows_and_takes_is_said() {
    let amount = scripts(
        "AFNumber_Format(2, 0, 3, 0, \"$ \", true);",
        "AFNumber_Keystroke(2, 0, 3, 0, \"$ \", true);",
        "",
    );
    assert_eq!(
        amount.shows().as_deref(),
        Some("$ 1,234.50; below zero in red, in brackets")
    );
    assert_eq!(amount.takes().as_deref(), Some("A number, such as 1234.56"));
    let day = scripts(
        "AFNumber_Format(0, 1, 0, 0, \"\", true);",
        "AFNumber_Keystroke(0, 1, 0, 0, \"\", true);",
        "AFRange_Validate(true, 1, true, 31);",
    );
    assert_eq!(day.shows().as_deref(), Some("1235"));
    assert_eq!(day.takes().as_deref(), Some("A number from 1 to 31"));
    let phone = scripts("AFSpecial_Format(2);", "AFSpecial_Keystroke(2);", "");
    assert_eq!(phone.shows().as_deref(), Some("(555) 123-4567"));
    let share = scripts("AFPercent_Format(1, 0);", "", "");
    assert_eq!(share.shows().as_deref(), Some("12.5%"));
    assert_eq!(share.takes(), None);
    let when = scripts(
        "AFDate_FormatEx(\"yyyy\");",
        "AFDate_KeystrokeEx(\"yyyy\");",
        "",
    );
    let year = chrono::Local::now().year().to_string();
    assert_eq!(when.shows(), Some(year.clone()));
    let takes = format!("A date written as yyyy, such as {year}");
    assert_eq!(when.takes(), Some(takes));
    let code = scripts("", "event.change = event.change.toUpperCase();", "");
    assert_eq!(code.takes().as_deref(), Some("Text, in capitals"));
    assert_eq!(
        (code.shows(), FieldScripts::default().takes()),
        (None, None)
    );
}
