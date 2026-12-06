//! IP2Location DB9 and DB11 rows.

use super::{
    coordinates::Microdegrees,
    source_csv::{CsvError, CsvLayout, CsvRow, parse_row, split_fields},
};

const DB9: &str = r#""16777216","16777471","AU","Australia","Queensland","Brisbane","-27.467940","153.028090","4000""#;

fn brisbane() -> CsvRow {
    CsvRow {
        first: 16_777_216,
        last: 16_777_471,
        country_code: "AU".to_owned(),
        country_name: "Australia".to_owned(),
        state: "Queensland".to_owned(),
        city: "Brisbane".to_owned(),
        latitude: Microdegrees::new(-27_467_940),
        longitude: Microdegrees::new(153_028_090),
        postal: "4000".to_owned(),
    }
}

#[test]
fn reads_db9_and_db11_rows_alike() {
    assert_eq!(parse_row(DB9), Ok((CsvLayout::Db9, brisbane())));
    let db11 = format!(r#"{DB9},"+10:00""#);
    assert_eq!(parse_row(&db11), Ok((CsvLayout::Db11, brisbane())));
}

#[test]
fn quoted_fields_keep_commas_and_doubled_quotes() {
    assert_eq!(
        split_fields(r#""Washington, D.C.","O""Brien",plain,"#),
        Ok(vec![
            "Washington, D.C.".to_owned(),
            "O\"Brien".to_owned(),
            "plain".to_owned(),
            String::new(),
        ])
    );
    assert_eq!(split_fields(r#""open"#), Err(CsvError::Unterminated));
    assert_eq!(split_fields(r#""a"b,c"#), Err(CsvError::TextAfterQuote));
    assert!(matches!(
        split_fields(&"x,".repeat(20)),
        Err(CsvError::FieldCount(_))
    ));
}

#[test]
fn rejects_rows_of_other_shapes_and_bad_numbers() {
    let eight = r#""0","1","-","-","-","-","0.000000","0.000000""#;
    assert_eq!(parse_row(eight), Err(CsvError::FieldCount(8)));
    let eleven = format!(r#"{DB9},"+10:00","extra""#);
    assert_eq!(parse_row(&eleven), Err(CsvError::FieldCount(11)));
    for (line, field) in [
        (DB9.replacen("16777216", "-1", 1), "first address"),
        (DB9.replacen("16777471", "", 1), "last address"),
        (DB9.replacen("16777216", "1.5", 1), "first address"),
    ] {
        assert!(
            matches!(parse_row(&line), Err(CsvError::Address { field: found, .. }) if found == field),
            "{line}"
        );
    }
    let seven_decimals = DB9.replacen("-27.467940", "-27.4679401", 1);
    assert!(matches!(
        parse_row(&seven_decimals),
        Err(CsvError::Coordinate {
            field: "latitude",
            ..
        })
    ));
}

#[test]
fn reads_ipv6_addresses_as_decimal_integers() {
    let row = r#""281470681743360","281470698520575","-","-","-","-","0.000000","0.000000","-""#;
    assert!(matches!(
        parse_row(row),
        Ok((
            CsvLayout::Db9,
            CsvRow {
                first: 0xffff_0000_0000,
                last: 0xffff_00ff_ffff,
                ..
            }
        ))
    ));
    let largest = row.replacen("281470698520575", &u128::MAX.to_string(), 1);
    assert!(matches!(
        parse_row(&largest),
        Ok((
            _,
            CsvRow {
                last: u128::MAX,
                ..
            }
        ))
    ));
}
