//! Host checks for the DOM text reflow plan (`src/text/measure.rs`).

#[path = "../../src/text/measure.rs"]
mod measure;

use measure::{DomProbe, figure_parts, plan_reflow};

#[test]
fn one_reflow_writes_each_distinct_probe_once() {
    let requests = vec![
        DomProbe::numeric("16px sans-serif", "tabular-nums", "1"),
        DomProbe::numeric("16px sans-serif", "tabular-nums", "12"),
        DomProbe::numeric("16px sans-serif", "tabular-nums", "1"),
        DomProbe::emoji("16px sans-serif", "🙂"),
        DomProbe::numeric("16px sans-serif", "tabular-nums", ""),
    ];
    let writes = plan_reflow(&requests, |_| false);
    assert_eq!(
        writes.len(),
        3,
        "empty and duplicate probes are not written"
    );
    assert_eq!(writes[0].text, "1");
    assert_eq!(writes[1].text, "12");
    assert_eq!(writes[2].text, "🙂");
    let again = plan_reflow(&writes, |probe| writes.iter().any(|kept| kept == probe));
    assert!(
        again.is_empty(),
        "a second pass reads the cache and writes nothing"
    );
}

#[test]
fn cached_probes_stay_out_of_the_write_phase() {
    let cached = DomProbe::numeric("16px sans-serif", "tabular-nums", "9");
    let fresh = DomProbe::numeric("16px sans-serif", "tabular-nums", "8");
    let writes = plan_reflow(&[cached.clone(), fresh.clone()], |probe| probe == &cached);
    assert_eq!(writes, vec![fresh]);
}

#[test]
fn figure_parts_are_characters_and_adjacent_pairs() {
    assert_eq!(
        figure_parts("12"),
        vec!["1".to_owned(), "2".to_owned(), "12".to_owned()]
    );
    assert_eq!(figure_parts(""), Vec::<String>::new());
}
