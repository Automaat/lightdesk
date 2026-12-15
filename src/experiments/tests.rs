use super::*;

fn design() -> Design {
    Design {
        hypothesis: "Compare opening shots".into(),
        factor: Factor::Opening,
        format: "carousel".into(),
        metric: Metric::Saves,
        variants: ["Wide".into(), "Close".into()],
    }
}

#[test]
fn keeps_zero_distinct_from_unknown_and_checks_measurement_age() {
    let mut p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    let mut d = design();
    p.saves = Some(0);
    p.observed_at = p.published_at + Duration::hours(180);
    assert_eq!(measure(&p, &d, &[]), Ok(0.));
    p.observed_at += Duration::milliseconds(1);
    assert_eq!(measure(&p, &d, &[]), Err("window"));
    p.observed_at = p.published_at + Duration::days(7);
    p.saves = None;
    assert_eq!(measure(&p, &d, &[]), Err("metric"));
    p.saves = Some(1);
    p.boosted = None;
    assert_eq!(measure(&p, &d, &[]), Err("unknown"));
    assert!(measure(&p, &d, std::slice::from_ref(&p.media_id)).is_ok());
    p.boosted = Some(true);
    assert_eq!(
        measure(&p, &d, std::slice::from_ref(&p.media_id)),
        Err("paid")
    );
    d.metric = Metric::Watch;
    assert!(d.check().is_err());
    d.format = "reel".into();
    assert!(d.check().is_ok());
    p.format = "reel".into();
    p.boosted = Some(false);
    p.watch_ms = Some(12_500);
    p.reach = Some(5);
    assert_eq!(measure(&p, &d, &[]), Ok(2.5));
    p.reach = Some(0);
    assert_eq!(measure(&p, &d, &[]), Err("reach"));
    d.variants[1] = "wide".into();
    assert!(d.check().is_err());
}

#[test]
fn overlapping_ranges_or_missing_results_never_drive_advice() {
    let p = crate::data::parse(crate::EXAMPLE).unwrap().remove(0);
    let mut rows = History::new();
    for (i, n) in [10, 11, 12, 1, 2, 10].into_iter().enumerate() {
        let mut row = p.clone();
        row.reach = Some(1000);
        row.saves = Some(n);
        rows.insert(i.to_string(), row);
    }
    let test = Test {
        id: "1".into(),
        version: "1".into(),
        created: Utc::now(),
        updated: Utc::now(),
        design: design(),
        cohorts: Cohorts {
            groups: [
                vec!["0".into(), "1".into(), "2".into()],
                vec!["3".into(), "4".into(), "5".into()],
            ],
            organic: vec![],
        },
    };
    assert!(test.result(&rows)["repeat"].is_null());
    rows.get_mut("5").unwrap().saves = Some(5);
    assert_eq!(test.result(&rows)["repeat"], 0);
    rows.remove("5");
    assert!(test.result(&rows)["repeat"].is_null());
}
