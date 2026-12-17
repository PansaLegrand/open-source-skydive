//! Exact arithmetic over already checked quotes. No evaluation of source
//! strings or model expressions. Only numbered placeholders receive results.
use serde::Deserialize;
use serde_json::{json, Value};

const SCALE: i64 = 10_000;
const MAX_CALCULATIONS: usize = 6;
const MAX_OPERANDS: usize = 12;
const MAX_LITERAL: usize = 32;
const INVALID: &str = "The calculation could not be verified against the quoted figures.";

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Sum,
    Difference,
    Product,
    Quotient,
    PercentOfTotal,
    PercentChange,
    ElapsedMinutes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Calculation {
    operation: Operation,
    operands: Vec<String>,
}

pub(super) fn schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_CALCULATIONS,
        "description": "Use [] without calculations. Put {{1}}, {{2}}, etc. in the draft for computed results. Add units or % outside the marker. Use {{abs:1}} for the unsigned magnitude when words such as fell by already give the direction.",
        "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["operation", "operands"],
            "properties": {
                "operation": {
                    "type": "string", "enum": ["sum", "difference", "product", "quotient", "percent_of_total", "percent_change", "elapsed_minutes"],
                    "description": "Difference subtracts every later operand from the first. Product multiplies two numbers. Quotient divides the first by the second. Percent_of_total uses [part, total] and percent_change uses [old, new]. Both return a signed percent. These four operations take exactly two operands and never round. For elapsed_minutes use exactly two cited 24-hour HH:MM strings [start, end] on the same day and clock. No seconds, date rollover or timezone conversion."
                },
                "operands": {
                    "type": "array", "minItems": 2, "maxItems": MAX_OPERANDS,
                    "items": {"type":"string","minLength":1,"maxLength":MAX_LITERAL},
                    "description": "Copy whole numeric tokens exactly from the quotes, including sign and grouping commas, without currency symbols or units. Or use an earlier result such as {{1}}. Exact decimals only, at most four fractional digits."
                }
            }
        }
    })
}

// A comma separates groups of three digits. Reject exponents, incomplete
// decimals and leading zeroes rather than reinterpreting a malformed value.
fn amount(raw: &str) -> Option<i64> {
    if raw.len() > MAX_LITERAL {
        return None;
    }
    let unsigned = raw.strip_prefix(['-', '+']).unwrap_or(raw);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, part)) if !part.is_empty() && part.len() <= 4 => (whole, part),
        Some(_) => return None,
        None => (unsigned, ""),
    };
    if whole.is_empty() || (whole.starts_with('0') && whole.len() > 1) {
        return None;
    }
    if whole.contains(',') {
        let mut groups = whole.split(',');
        if !(1..=3).contains(&groups.next()?.len()) || !groups.all(|group| group.len() == 3) {
            return None;
        }
    }
    let mut digits = whole.replace(',', "");
    digits.push_str(fraction);
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = digits
        .parse::<i128>()
        .ok()?
        .checked_mul(10i128.pow(4 - fraction.len() as u32))?;
    i64::try_from(if raw.starts_with('-') { -value } else { value }).ok()
}

fn display(value: i64, absolute: bool) -> String {
    let sign = if value < 0 && !absolute { "-" } else { "" };
    let units = value.unsigned_abs();
    let scale = SCALE as u64;
    let raw = format!("{sign}{}.{:04}", units / scale, units % scale);
    raw.trim_end_matches('0').trim_end_matches('.').to_owned()
}

// Neither an operand nor a replacement may form part of another number,
// date, time, range or identifier. Currency prefixes and percent suffixes
// are presentation only. Parentheses around input amounts are ambiguous.
fn standalone(before: &str, after: &str, input: bool) -> bool {
    let left = before.strip_suffix(['$', '€', '£', '¥']).unwrap_or(before);
    if let Some(prefix) = left.strip_suffix(':') {
        if prefix.ends_with(char::is_numeric) {
            return false;
        }
    } else if !left.ends_with(|c: char| {
        c.is_whitespace() || matches!(c, '=' | '|' | ';' | '[' | '"') || (!input && c == '(')
    }) && !left.is_empty()
    {
        return false;
    }
    // Reject parts of space-grouped amounts without rejecting a label
    // ending in a digit, such as a quarter or a version name.
    let prior_number = left.split_whitespace().next_back().is_some_and(|token| {
        token
            .trim_start_matches(['$', '€', '£', '¥', '-', '+'])
            .starts_with(char::is_numeric)
            && token.ends_with(char::is_numeric)
    });
    if left.trim_end().ends_with(['-', '+', '−'])
        || (input && (prior_number || after.trim_start().starts_with(char::is_numeric)))
    {
        return false;
    }
    let right = after.strip_prefix('%').unwrap_or(after);
    let right = right.strip_prefix([',', '.']).unwrap_or(right);
    right.is_empty()
        || right.starts_with(|c: char| {
            c.is_whitespace() || matches!(c, ';' | '|' | ')' | ']' | '"' | '!' | '?')
        })
}

fn quoted(quotes: &[String], literal: &str) -> bool {
    quotes.iter().any(|quote| {
        quote
            .match_indices(literal)
            .any(|(at, _)| standalone(&quote[..at], &quote[at + literal.len()..], true))
    })
}

// Results are one-based in the model interface. Forward references and
// cycles are impossible because each lookup uses only completed results.
fn reference(raw: &str, results: &[i64], used: &mut [bool]) -> Option<i64> {
    let [number @ b'1'..=b'9'] = raw.as_bytes() else {
        return None;
    };
    let index = usize::from(*number - b'1');
    let result = *results.get(index)?;
    used[index] = true;
    Some(result)
}

// Clock arithmetic is separate from decimal arithmetic. Endpoints are
// complete, explicit HH:MM values. Never infer AM/PM or wrap at midnight.
fn minute(raw: &str) -> Option<i64> {
    let [h1, h2, b':', m1, m2] = raw.as_bytes() else {
        return None;
    };
    if ![h1, h2, m1, m2].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours = (h1 - b'0') * 10 + (h2 - b'0');
    let minutes = (m1 - b'0') * 10 + (m2 - b'0');
    (hours < 24 && minutes < 60).then_some(i64::from(hours) * 60 + i64::from(minutes))
}

fn clock_span(raw: &str) -> Option<[i64; 2]> {
    let mut endpoints = raw.split('-');
    let first = minute(endpoints.next()?)?;
    let last = match endpoints.next() {
        Some(value) => {
            let last = minute(value)?;
            if last <= first || endpoints.next().is_some() {
                return None;
            }
            last
        }
        None => first,
    };
    Some([first, last])
}

// This is a clock-only calculation. Do not convert dates, offsets or zones.
// In particular do not combine clocks with conflicting calendar labels.
fn duration(operands: &[String], quotes: &[String]) -> Option<(i64, String)> {
    let [start, end] = operands else {
        return None;
    };
    let (from, to) = (minute(start)?, minute(end)?);
    if from >= to {
        return None;
    }
    let mut found = [false; 2];
    let mut weekday = None;
    for line in quotes {
        let line = line.replace(['–', '—'], "-").replace(" - ", "-");
        for field in line.split(['|', ';', ',', '(', ')', '[', ']']) {
            let mut after_clock = false;
            for word in field.split_whitespace() {
                let token = word.strip_suffix('.').unwrap_or(word);
                if token.chars().any(char::is_numeric) {
                    let span = clock_span(token)?;
                    found[0] |= span.contains(&from);
                    found[1] |= span.contains(&to);
                    after_clock = !word.ends_with('.');
                    continue;
                }
                let label = token.to_ascii_lowercase();
                if matches!(label.as_str(), "utc" | "to" | "until") {
                    after_clock &= !word.ends_with('.');
                    continue;
                }
                if after_clock
                    || token.contains('/')
                    || matches!(
                        label.as_str(),
                        "am" | "pm" | "a.m" | "p.m" | "yesterday" | "tomorrow" | "overnight"
                    )
                    || ((2..=5).contains(&token.len())
                        && token.bytes().all(|c| c.is_ascii_uppercase()))
                {
                    return None;
                }
                if matches!(
                    label.as_str(),
                    "monday"
                        | "tuesday"
                        | "wednesday"
                        | "thursday"
                        | "friday"
                        | "saturday"
                        | "sunday"
                ) && weekday.get_or_insert_with(|| label.clone()) != &label
                {
                    return None;
                }
            }
        }
    }
    if found != [true, true] {
        return None;
    }
    let elapsed = to - from;
    let clock = |t: i64| format!("{:02}:{:02}", t / 60, t % 60);
    Some((
        elapsed * SCALE,
        format!("{} − {} = {elapsed} minutes", clock(to), clock(from)),
    ))
}

// Divide only once, after scaling. In particular, part / total can need
// more places than the corresponding percentage. Never round either result.
fn exact(numerator: i128, denominator: i128) -> Option<i64> {
    if numerator.checked_rem(denominator)? != 0 {
        return None;
    }
    i64::try_from(numerator.checked_div(denominator)?).ok()
}

impl Calculation {
    fn evaluate(
        &self,
        quotes: &[String],
        results: &[i64],
        used: &mut [bool],
    ) -> Option<(i64, String)> {
        if matches!(self.operation, Operation::ElapsedMinutes) {
            return duration(&self.operands, quotes);
        }
        if !(2..=MAX_OPERANDS).contains(&self.operands.len()) {
            return None;
        }
        let values = self
            .operands
            .iter()
            .map(|raw| {
                if let Some(marker) = raw.strip_prefix("{{") {
                    return reference(marker.strip_suffix("}}")?, results, used);
                }
                let value = amount(raw)?;
                quoted(quotes, raw).then_some(value)
            })
            .collect::<Option<Vec<_>>>()?;
        // Use the validated numbers, including substitutions, never the raw strings.
        let terms: Vec<_> = values
            .iter()
            .map(|&n| {
                let literal = display(n, false);
                if n < 0 {
                    format!("({literal})")
                } else {
                    literal
                }
            })
            .collect();
        let first = values[0];
        // Widen before multiplying or subtracting. A pair of i64 values,
        // their product, or their difference times 100 * SCALE fit in i128.
        let pair = || {
            let [a, b] = values.as_slice() else {
                return None;
            };
            Some((i128::from(*a), i128::from(*b)))
        };
        let scale = i128::from(SCALE);
        let (value, expression, suffix) = match self.operation {
            Operation::ElapsedMinutes => return None,
            Operation::Sum => (
                values[1..]
                    .iter()
                    .copied()
                    .try_fold(first, i64::checked_add)?,
                terms.join(" + "),
                "",
            ),
            Operation::Difference => (
                values[1..]
                    .iter()
                    .copied()
                    .try_fold(first, i64::checked_sub)?,
                terms.join(" − "),
                "",
            ),
            Operation::Product => {
                let (a, b) = pair()?;
                (exact(a * b, scale)?, terms.join(" × "), "")
            }
            Operation::Quotient => {
                let (a, b) = pair()?;
                (exact(a * scale, b)?, terms.join(" ÷ "), "")
            }
            Operation::PercentOfTotal => {
                let (part, total) = pair()?;
                (
                    exact(part * 100 * scale, total)?,
                    format!("{} ÷ {} × 100", terms[0], terms[1]),
                    "%",
                )
            }
            Operation::PercentChange => {
                let (old, new) = pair()?;
                (
                    exact((new - old) * 100 * scale, old)?,
                    format!("({} − {}) ÷ {} × 100", terms[1], terms[0], terms[0]),
                    "%",
                )
            }
        };
        Some((
            value,
            format!("{expression} = {}{suffix}", display(value, false)),
        ))
    }
}

#[cfg(test)]
pub(super) fn render(
    text: &str,
    quotes: &[String],
    calculations: &[Calculation],
) -> Result<String, &'static str> {
    render_checked(text, quotes, calculations).map(|(text, _)| text)
}

pub(super) fn render_checked(
    text: &str,
    quotes: &[String],
    calculations: &[Calculation],
) -> Result<(String, Vec<String>), &'static str> {
    if calculations.len() > MAX_CALCULATIONS {
        return Err(INVALID);
    }
    let mut used = [false; MAX_CALCULATIONS];
    let mut results = Vec::with_capacity(calculations.len());
    let mut equations = Vec::with_capacity(calculations.len());
    for calculation in calculations {
        let (value, equation) = calculation
            .evaluate(quotes, &results, &mut used)
            .ok_or(INVALID)?;
        results.push(value);
        equations.push(equation);
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let (before, marked) = rest.split_at(start);
        let (marker, after) = marked[2..].split_once("}}").ok_or(INVALID)?;
        let magnitude = marker.strip_prefix("abs:");
        let value = reference(magnitude.unwrap_or(marker), &results, &mut used).ok_or(INVALID)?;
        if before.contains("}}") || !standalone(before, after, false) {
            return Err(INVALID);
        }
        out.push_str(before);
        out.push_str(&display(value, magnitude.is_some()));
        rest = after;
    }
    if rest.contains("}}") || used[..results.len()].contains(&false) {
        return Err(INVALID);
    }
    out.push_str(rest);
    Ok((out, equations))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Operation::{
        Difference, ElapsedMinutes, PercentChange, PercentOfTotal, Product, Quotient, Sum,
    };

    fn calc(operation: Operation, numbers: &[&str]) -> Calculation {
        Calculation {
            operation,
            operands: numbers.iter().map(|n| n.to_string()).collect(),
        }
    }

    #[test]
    fn signed_changes_and_magnitudes_are_exact_and_display_only() {
        let quotes = ["Opening 480 tickets, closing 360 tickets.".into()];
        let calculations = [
            calc(Difference, &["360", "480"]),
            calc(PercentChange, &["480", "360"]),
            calc(Sum, &["480", "{{1}}"]),
        ];
        assert_eq!(
            render(
                "Fell by {{abs:1}} ({{abs:2}}%). Change {{2}}%. Now {{3}}.",
                &quotes,
                &calculations
            ),
            Ok("Fell by 120 (25%). Change -25%. Now 360.".into())
        );
        let altered = [
            calc(Difference, &["360", "480"]),
            calc(Sum, &["480", "{{abs:1}}"]),
        ];
        assert!(render("{{2}}", &quotes, &altered).is_err());
    }

    #[test]
    fn chained_operations_bind_only_the_reviewed_quoted_amounts() {
        let quotes = [
            "Opening $1,200.01. Received $75.9.".into(),
            "Fees 13.25 and 0.0001.".into(),
        ];
        let calculations = [
            calc(Sum, &["1,200.01", "75.9"]),
            calc(Difference, &["{{1}}", "13.25", "0.0001"]),
        ];
        assert_eq!(
            render("Closing amount ${{2}}.", &quotes, &calculations),
            Ok("Closing amount $1262.6599.".into())
        );
        assert!(render("{{2}}", &quotes[..1], &calculations).is_err());
        let periods = ["Q1 $800. Q2 $920.".into()];
        assert_eq!(
            render("{{1}}%", &periods, &[calc(PercentChange, &["800", "920"])]),
            Ok("15%".into())
        );
        let decimals = ["+0.1 plus 0.2 less 0.3. Signed adjustment -4.30.".into()];
        assert_eq!(
            render("{{1}}", &decimals, &[calc(Sum, &["+0.1", "0.2", "-4.30"])]),
            Ok("-4".into())
        );
        assert_eq!(
            render("{{1}}", &decimals, &[calc(PercentChange, &["+0.1", "0.3"])]),
            Ok("200".into())
        );
    }

    #[test]
    fn reject_partial_numbers_identifiers_and_untrusted_expressions() {
        for quote in [
            "112",
            "125",
            "12.75",
            "0.12",
            "12,000",
            "1,012",
            "ID-12",
            "RX12",
            "12k",
            "12:30",
            "13:12",
            "2026-12-17",
            "-12",
            "-$12",
            "($12)",
            "12/20",
            "12e4",
            "−12",
            "12 500",
            "12.00001",
        ] {
            let data = [quote.to_string(), "Offset 5".into()];
            assert!(
                render("{{1}}", &data, &[calc(Sum, &["12", "5"])]).is_err(),
                "{quote}"
            );
        }
        for raw in [
            "", " ", " 3", "1+2", "1,2", "12,34", "1,0000", "1,000,01", "1.00000", ".1", "1.",
            "0x10", "03", "NaN", "1e2", "12%", "{{0}}",
        ] {
            let data = [format!("Value {raw} and 5")];
            assert!(
                render("{{1}}", &data, &[calc(Sum, &[raw, "5"])]).is_err(),
                "{raw}"
            );
        }
    }

    #[test]
    fn no_unused_results_missing_references_or_numeric_concatenation() {
        let quotes = ["Values 2 and 8.".into()];
        let one = [calc(Sum, &["2", "8"])];
        for text in [
            "10",
            "{{0}}",
            "{{2}}",
            "{{01}}",
            "{{1}",
            "{{1}}}",
            "{{amount}}",
            "{{1}}0",
            "{{1}}.5",
            "{{1}},000",
            "9{{1}}",
            "-{{1}}",
            "{{1}}{{1}}",
            "{{abs:7}}",
        ] {
            assert!(render(text, &quotes, &one).is_err(), "{text}");
        }
        assert!(render("{{1}}", &quotes, &[]).is_err());
        assert_eq!(
            render("Plain answer.", &[], &[]),
            Ok("Plain answer.".into())
        );
        assert!(render(
            "{{1}}",
            &quotes,
            &[calc(Sum, &["{{2}}", "2"]), calc(Sum, &["2", "8"])]
        )
        .is_err());
        assert!(render(
            "{{1}}",
            &quotes,
            &[calc(Sum, &["2", "8"]), calc(Sum, &["2", "8"])]
        )
        .is_err());
    }

    #[test]
    fn no_overflow_zero_denominator_or_implicit_rounding() {
        let high = "922337203685477.5807";
        let low = "-922337203685477.5808";
        let quotes = [format!("Values {high}, {low}, 0.0001, 0, 3 and 4.")];
        for op in [
            calc(Sum, &[high, "0.0001"]),
            calc(Difference, &[low, "0.0001"]),
            calc(PercentChange, &["0", "3"]),
            calc(PercentChange, &["3", "4"]),
            calc(PercentChange, &["0.0001", high]),
            calc(PercentChange, &["3", "4", "0"]),
            calc(Sum, &["3"]),
            calc(Sum, &["4"; MAX_OPERANDS + 1]),
        ] {
            assert!(render("{{1}}", &quotes, &[op]).is_err());
        }
        assert_eq!(
            render("{{abs:1}}", &quotes, &[calc(Sum, &[low, "0"])]),
            Ok("922337203685477.5808".into())
        );
        let too_many = (0..=MAX_CALCULATIONS)
            .map(|_| calc(Sum, &["3", "4"]))
            .collect::<Vec<_>>();
        assert!(render("{{1}}", &quotes, &too_many).is_err());
    }

    #[test]
    fn working_shows_signed_results_and_resolved_operands() {
        let result = render_checked(
            "Growth {{1}} units ({{2}}%). Net {{3}}.",
            &["Reported 800 and 920. Correction -1.5.".into()],
            &[
                calc(Difference, &["920", "800"]),
                calc(PercentChange, &["800", "920"]),
                calc(Sum, &["{{1}}", "-1.5"]),
            ],
        )
        .unwrap();
        assert_eq!(result.0, "Growth 120 units (15%). Net 118.5.");
        assert_eq!(
            result.1,
            [
                "920 − 800 = 120",
                "(920 − 800) ÷ 800 × 100 = 15%",
                "120 + (-1.5) = 118.5"
            ]
        );
    }

    #[test]
    fn exact_products_ratios_and_shares_use_signed_values_and_references() {
        let quotes = ["Adjustment -12.50 per item. Returned 4 items. Total $200.".into()];
        let ops = [
            calc(Product, &["-12.50", "4"]),
            calc(Quotient, &["{{1}}", "4"]),
            calc(PercentOfTotal, &["{{1}}", "200"]),
            calc(Quotient, &["{{1}}", "-12.50"]),
        ];
        let (answer, workings) = render_checked(
            "Adjusted {{1}} at {{2}} per item. Share {{3}}% for {{4}} items.",
            &quotes,
            &ops,
        )
        .unwrap();
        assert_eq!(
            answer,
            "Adjusted -50 at -12.5 per item. Share -25% for 4 items."
        );
        assert_eq!(
            workings,
            [
                "(-12.5) × 4 = -50",
                "(-50) ÷ 4 = -12.5",
                "(-50) ÷ 200 × 100 = -25%",
                "(-50) ÷ (-12.5) = 4",
            ]
        );
        let figures = ["Exact inputs 0.0001, 100, 0.2 and 0.25.".into()];
        assert_eq!(
            render(
                "{{1}}% and {{2}}",
                &figures,
                &[
                    calc(PercentOfTotal, &["0.0001", "100"]),
                    calc(Product, &["0.2", "0.25"])
                ]
            ),
            Ok("0.0001% and 0.05".into())
        );
    }

    #[test]
    fn reject_unquoted_operands_wrong_arity_overflow_and_precision_loss() {
        let max = "922337203685477.5807";
        let min = "-922337203685477.5808";
        let quotes = [format!("Values {max}, {min}, -1, 0, 1, 2, 3 and 0.0001.")];
        for op in [
            calc(Product, &[max, "2"]),
            calc(Product, &[min, "-1"]),
            calc(Product, &["0.0001", "0.0001"]),
            calc(Quotient, &["1", "0"]),
            calc(Quotient, &["1", "3"]),
            calc(Quotient, &[max, "0.0001"]),
            calc(Quotient, &[min, "-1"]),
            calc(PercentOfTotal, &["1", "0"]),
            calc(PercentOfTotal, &["1", "3"]),
            calc(PercentOfTotal, &[min, "0.0001"]),
        ] {
            assert!(render("{{1}}", &quotes, &[op]).is_err());
        }
        for args in [
            &["1"][..],
            &["1", "2", "3"],
            &["1", "1234"],
            &["{{1}}", "2"],
        ] {
            for op in [Product, Quotient, PercentOfTotal] {
                assert!(render("{{1}}", &quotes, &[calc(op, args)]).is_err());
            }
        }
        assert_eq!(
            render(
                "{{1}} {{2}} {{3}}%",
                &quotes,
                &[
                    calc(Product, &[max, "1"]),
                    calc(Quotient, &[min, "1"]),
                    calc(PercentOfTotal, &[max, max])
                ]
            ),
            Ok(format!("{max} {min} 100%"))
        );
    }

    #[test]
    fn elapsed_minutes_use_whole_quoted_times_including_range_endpoints() {
        let quotes = [
            "Meeting rooms | Thursday | UTC".into(),
            "Cedar | Production review | 13:20–14:10 | confirmed".into(),
            "Cedar | Partner call | 13:55-14:35 | confirmed".into(),
        ];
        let operations = [calc(ElapsedMinutes, &["13:55", "14:10"])];
        let result = render_checked("Overlap {{1}} minutes.", &quotes, &operations).unwrap();
        assert_eq!(result.0, "Overlap 15 minutes.");
        assert_eq!(result.1, ["14:10 − 13:55 = 15 minutes"]);
        assert!(render("{{1}}", &quotes[..2], &operations).is_err());
        for line in [
            "Start 13:55 UTC. End 14:10 UTC.",
            "13:55 - 14:10",
            "13:55—14:10",
        ] {
            assert_eq!(
                render("{{1}}", &[line.into()], &operations),
                Ok("15".into())
            );
        }
    }

    #[test]
    fn elapsed_minutes_reject_invented_units_ambiguous_clocks_and_rollover() {
        let operation = [calc(ElapsedMinutes, &["13:55", "14:10"])];
        for quote in [
            "113:55 14:10",
            "13:55:00 14:10",
            "13:55 14:10:00",
            "13:55 14:100",
            "13:55 14:10.5",
            "13:55 14:11",
            "13:55 PM 14:10",
            "13:55Z 14:10",
            "UTC+13:55 14:10",
            "13:55 PST 14:10 UTC",
            "13:55 pst 14:10 UTC",
            "13:55 14:10+01:00",
            "13:55 and 14:10 tomorrow",
            "Monday 13:55, Tuesday 14:10",
            "2026-12-17 13:55 2026-12-18 14:10",
            "Start 13:55–00:01 end 14:10",
        ] {
            assert!(
                render("{{1}}", &[quote.into()], &operation).is_err(),
                "{quote}"
            );
        }
        for pair in [
            ["23:55", "00:05"],
            ["13:55", "24:00"],
            ["13:60", "14:00"],
            ["9:00", "09:01"],
            ["13:55", "13:55"],
            ["{{1}}", "14:10"],
            ["13:55:00", "14:10"],
        ] {
            assert!(render("{{1}}", &[pair.join(" ")], &[calc(ElapsedMinutes, &pair)]).is_err());
        }
    }

    #[test]
    fn strict_bounded_calculation_schema_matches_the_decoder() {
        let schema = schema();
        assert_eq!(schema["maxItems"], MAX_CALCULATIONS);
        assert_eq!(schema["items"]["additionalProperties"], false);
        assert_eq!(
            schema["items"]["required"],
            json!(["operation", "operands"])
        );
        for op in [
            "sum",
            "difference",
            "product",
            "quotient",
            "percent_of_total",
            "percent_change",
            "elapsed_minutes",
        ] {
            assert!(serde_json::from_value::<Calculation>(
                json!({"operation":op,"operands":["1","2"]})
            )
            .is_ok());
        }
        for raw in [
            r#"{"operation":"sum","operands":[1,2]}"#,
            r#"{"operation":"other","operands":["1","2"]}"#,
            r#"{"operation":"sum","operands":["1","2"],"result":3}"#,
            r#"{"operation":"sum","operation":"difference","operands":["1","2"]}"#,
        ] {
            assert!(serde_json::from_str::<Calculation>(raw).is_err());
        }
    }
}
