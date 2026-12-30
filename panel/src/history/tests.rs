use super::*;
use crate::i18n::{EN, FR};
use crate::recent::demo_entries;

use std::rc::Rc;

// Exercise the v1 field names and nullable values after projection.
fn live(lang: Lang, entry: &Entry) -> Value {
    json!(super::live(lang, entry))
}
fn imported(lang: Lang, index: usize, entry: &HistoryEntry) -> Value {
    json!(super::imported(lang, index, entry))
}

// Reference queries exercise the search text and retained categories
// independently of the frontend's journal and selection state.
// Only an explicit change of filter can choose a new first match.
// Eviction, withdrawal or the expiry of a filtered field clears the inspector.
fn selection(shown: &[Rc<Record>], selected: Option<Key>, refiltered: bool) -> Option<usize> {
    if let Some(selected) = selected {
        let index = shown.iter().position(|record| record.key == selected);
        if index.is_some() || !refiltered {
            return index;
        }
    }
    (!shown.is_empty()).then_some(0)
}
fn filter_names(lang: Lang) -> [&'static str; 8] {
    [
        lang.tr("All"),
        lang.tr("Gain"),
        lang.tr("Ceiling"),
        lang.tr("Links"),
        lang.tr("Mute"),
        lang.tr("Channels"),
        lang.tr("Positions"),
        lang.tr("Settings tracking"),
    ]
}

// Counts describe the searched scope before applying any category. A mixed
// reception counts once in All and once in every retained category.
fn matching(
    records: &[Rc<Record>],
    app: Option<ApplicationId>,
    query: &str,
    filter: u32,
) -> ([usize; 8], Vec<Rc<Record>>) {
    let query = query.trim().to_lowercase();
    // A numeric query that overflows is still an opening lookup. Imported
    // records have no local opening, so their titles and keys stay searchable.
    let number = query
        .strip_prefix('#')
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .map(str::parse::<u64>);
    let mut counts = [0; 8];
    let mut shown = Vec::new();
    for record in records.iter().filter(|r| {
        r.in_scope(app)
            && match (r.key, &number) {
                (Key::Change(_, id), Some(n)) => n.as_ref().is_ok_and(|v| id.0 == *v),
                _ => r.search.contains(&query),
            }
    }) {
        for (index, count) in counts.iter_mut().enumerate() {
            *count += usize::from(record.fields.matches(index as u32));
        }
        if record.fields.matches(filter) {
            shown.push(record.clone());
        }
    }
    (counts, shown)
}

// Even a single opening can have observations under different identities.
// Re-evaluate the header for every filter, search and incoming batch.
fn common_identity(
    scope: Option<ApplicationId>,
    query: &str,
    rows: &[Rc<Record>],
) -> Option<String> {
    let first = rows.first()?;
    let app = first.app?;
    let Key::Change(_, opening) = first.key else {
        return None;
    };
    if let Some(scope) = scope {
        if scope != app {
            return None;
        }
    } else {
        // A global free-text search keeps the identity on each row.
        let digits = query.trim().strip_prefix('#')?;
        if digits.parse::<u64>().ok()? != opening.0 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    rows.iter()
        .all(|row| {
            row.app == Some(app)
                && row.cells[2] == first.cells[2]
                && matches!(row.key, Key::Change(_, id) if id == opening)
        })
        .then(|| format!("{} · {}", first.cells[2], first.cells[1]))
}

fn settings_rows(readings: &[Levels]) -> Vec<Entry> {
    use crate::recent::Recent;
    use volume_scout_core::{Catalog, IdentityId, Playback};
    use volume_scout_native::Change;
    use volume_scout_observer::{Epoch, Serial};
    let mut recent = Recent::default();
    let mut catalog = Catalog::new([(IdentityId(1), "Zen".into())]).unwrap();
    let opening = PlaybackId(3);
    catalog
        .replace_playbacks(Some(
            (1..=4)
                .map(|n| Playback {
                    id: PlaybackId(n),
                    identity: Some(IdentityId(1)),
                    gain: Some(1.),
                    ceiling: Some(10.),
                    mute: Some(false),
                    channels: Some(vec![1., 1.]),
                    scope: None,
                })
                .collect(),
        ))
        .unwrap();
    for (i, levels) in readings.iter().enumerate() {
        let n = i as u64 + 41;
        recent.observe_event(
            &Change::Props(Serial(33), opening),
            &catalog,
            Epoch(1),
            n,
            |id| {
                assert_eq!(id, opening);
                Some((n, levels))
            },
            |_| None,
        );
    }
    recent.entries().into_iter().rev().collect()
}

#[test]
fn reference_readings_retain_both_sides_and_distinguish_tracking_from_changes() {
    let mut reading = Levels {
        gain: Some(1.),
        ceiling: Some(10.),
        mute: Some(false),
        channels: Some(vec![1., 1.]),
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Default::default()
    };
    let mut readings = vec![reading.clone()];
    reading.gain = Some(0.25);
    readings.push(reading.clone());
    reading.mute = Some(true);
    readings.push(reading);
    readings.push(Levels {
        ceiling: Some(0.5),
        ..Default::default()
    });
    readings.push(readings[0].clone());
    let mut reading = readings[0].clone();
    reading.channels = Some(vec![0., 0.5]);
    readings.push(reading.clone());
    reading.map.as_mut().unwrap().reverse();
    readings.push(reading);
    let entries = settings_rows(&readings);
    assert_eq!(entries.len(), 6);
    for (i, entry) in entries.iter().enumerate() {
        let row = Record::live(EN, entry);
        let (a, b) = (41 + i, 42 + i);
        assert!(
            row.details
                .contains(&format!("Playback #3  ·  Reception {b}"))
        );
        assert!(
            row.details
                .contains(&format!("Before {a} · After {b} · Epoch 1"))
        );
        let filters = (1..=7)
            .filter(|n| row.fields.matches(*n))
            .collect::<Vec<_>>();
        assert_eq!(
            filters,
            [vec![1], vec![4], vec![2, 7], vec![2, 7], vec![5], vec![6]][i]
        );
    }
    let gain = Record::live(EN, &entries[0]);
    assert!(gain.search.contains(&gain.cells[0]));
    assert!(gain.search.contains("unmuted") && gain.search.contains("before 41"));
    assert!(
        Record::live(FR, &entries[0])
            .search
            .contains("sans sourdine")
    );
    let overview = gain.evidence.unwrap();
    assert!(overview.identical.contains(&("Channels", "1× · 1×".into())));
    assert_eq!(
        overview.receipt.supplemental,
        [Supplement {
            name: "Position codes in received order",
            previous: "FL · FR".into(),
            event: None,
        }]
    );
    assert_eq!(
        Record::live(FR, &entries[1]).cells[3],
        "Sourdine activée · Plafond inchangé à 10× · Gain inchangé à 0,25×"
    );
    let missing = Record::live(FR, &entries[2]);
    let event = missing.evidence.as_ref().unwrap();
    assert_eq!(event.title, "Le plafond baisse");
    assert_eq!(
        event.tracking[0].values,
        [
            ("Gain", "0,25×".into()),
            ("Sourdine", "Activée".into()),
            ("Canaux", "1× · 1×".into()),
            ("Positions", "Gauche · Droite".into())
        ]
    );
    assert!(event.identical.is_empty() && event.missing.is_empty());
    assert_eq!(event.receipt.supplemental[0].previous, "FL · FR");
    assert_eq!(
        event.receipt.supplemental[0].event.as_deref(),
        Some("Inconnus")
    );
    assert!(
        missing
            .details
            .contains("Mesure interrompue · Gain, Sourdine, Canaux, Positions")
    );
    let resumed = Record::live(FR, &entries[3]);
    assert!(
        resumed
            .details
            .contains("Nouvelle référence · Gain, Sourdine, Canaux, Positions")
    );
    let recovery = resumed.evidence.as_ref().unwrap();
    assert_eq!(
        (recovery.receipt.previous, recovery.receipt.event),
        (44, 45)
    );
    assert_eq!(recovery.receipt.supplemental[0].previous, "Inconnus");
    assert_eq!(
        recovery.receipt.supplemental[0].event.as_deref(),
        Some("FL · FR")
    );
    assert!(recovery.tracking[0].values.contains(&("Gain", "1×".into())));
    assert!(resumed.search.contains("gauche 1×"));
    assert!(!resumed.details.contains("0,25×"));
    assert_eq!(resumed.details.matches('→').count(), 1);
    assert!(resumed.cells[3].contains("4 mesures de nouveau disponibles"));
    assert!(missing.cells[3].contains("4 mesures indisponibles"));
}

#[test]
fn order_and_position_changes_are_visible_before_expanding_the_readings() {
    let make = |values, map: Option<[&str; 2]>| Levels {
        channels: Some(values),
        map: map.map(|pair| pair.map(str::to_owned).to_vec()),
        ..Default::default()
    };
    let front = Some(["FL", "FR"]);
    let entries = settings_rows(&[
        make(vec![0., 0.5], front),
        make(vec![0.5, 0.], Some(["FR", "FL"])),
        make(vec![0.5, 0.], front),
        make(vec![0., 0.], None),
        make(vec![0., 1.], None),
        make(vec![0., 1.], front),
    ]);
    let rows = entries
        .iter()
        .map(|entry| Record::live(FR, entry))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 5);
    assert!(rows[0].cells[3].contains("Ordre inversé, mêmes niveaux"));
    assert!(rows[1].cells[3].contains("changent de côté"));
    assert_eq!(rows[0].order_by_rank(), Some(false));
    assert_eq!(rows[1].order_by_rank(), Some(true));
    let first = rows[0].metadata();
    assert_eq!(
        first["comparison"]["channels"]["order"],
        json!({
            "before": [[0, 0.], [1, 0.5]],
            "after": [[1, 0.5], [0, 0.]],
            "same_sides": true,
        })
    );
    assert_eq!(
        rows[1].metadata()["comparison"]["channels"]["order"]["same_sides"],
        false
    );
    assert!(first["comparison"].get("summary").is_none());
    for duplicate in ["note", "summary"] {
        assert!(first["comparison"]["channels"].get(duplicate).is_none());
    }
    let equal = settings_rows(&[
        make(vec![1., 1.], front),
        make(vec![1., 1.], Some(["FR", "FL"])),
        make(vec![0., 1.], Some(["FL", "FL"])),
    ]);
    // Equal levels follow the known sides. Ambiguous positions do not
    // establish a connection, even when the vector changed too.
    assert_eq!(Record::live(FR, &equal[0]).order_by_rank(), Some(false));
    assert_eq!(Record::live(FR, &equal[1]).order_by_rank(), None);
    let record = rows[1].metadata();
    let channels = &record["comparison"]["channels"];
    assert_eq!(channels["title"], "Les niveaux changent de côté");
    assert_eq!(channels["rows"][0][2], "0,5×");
    assert_eq!(channels["rows"][1][2], "0×");
    assert!(rows[1].search.contains("gauche 0,5× · droite 0×"));
    assert!(rows[2].fields.settings.tracking);
    assert!(rows[1].fields.matches(6) && !rows[1].fields.matches(5));
    assert!(rows[2].cells[3].contains("Suivi interrompu · Positions"));
    assert!(!rows[2].cells[3].contains("Gauche"));
    assert!(rows[3].cells[3].contains("Rang 2 0× → 1×"));
    assert!(rows[3].cells[3].contains("Positions indisponibles"));
    assert!(!rows[3].fields.matches(7));
    assert!(rows[4].cells[3].contains("Suivi repris · Positions"));
    assert!(rows[4].cells[3].contains("Droite 1×") && !rows[4].cells[3].contains('→'));
    let expected = [("Gauche", "0×".to_owned()), ("Droite", "1×".to_owned())];
    assert_eq!(
        rows[4].evidence.as_ref().unwrap().tracking[0].values[..2],
        expected
    );
    let recovered = rows[4].evidence.as_ref().unwrap();
    assert!(
        !recovered
            .identical
            .iter()
            .any(|(name, _)| *name == "Canaux")
    );
    assert_eq!(
        recovered.receipt.supplemental,
        [
            Supplement {
                name: "Codes de position dans l’ordre reçu",
                previous: "Inconnus".into(),
                event: Some("FL · FR".into())
            },
            Supplement {
                name: "Niveaux inchangés dans l’ordre reçu",
                previous: "0× · 1×".into(),
                event: None
            }
        ]
    );
    let mut before = make(vec![0., 1.], None);
    before.gain = Some(1.);
    let mut after = make(vec![0., 1.], Some(["4", "3"]));
    after.gain = Some(0.);
    let baseline = settings_rows(&[before.clone(), after.clone()])
        .pop()
        .unwrap();
    let display = Record::live(EN, &baseline).evidence.unwrap();
    assert_eq!(display.receipt.supplemental[1].previous, "0× · 1×");
    assert!(display.baseline.contains(&("Left", "1×".into())));
    // The gain change also retains this pair after tracking expires.
    let mut series = vec![after.clone(), before.clone(), after.clone()];
    before.gain = after.gain;
    for _ in 0..100 {
        series.extend([before.clone(), after.clone()]);
    }
    let expired = settings_rows(&series);
    let retained = Record::live(EN, &expired[1]);
    assert!(retained.fields.gain && !retained.fields.settings.tracking);
    let display = retained.evidence.unwrap();
    assert_eq!(display.receipt.supplemental[1].previous, "0× · 1×");
    assert!(display.tracking[0].values.contains(&("Left", "1×".into())));
    let first_levels = settings_rows(&[
        Levels {
            map: Some(vec!["FL".into(), "FR".into()]),
            ..Default::default()
        },
        make(vec![1., 0.], Some(["FR", "FL"])),
    ]);
    let first = Record::live(FR, &first_levels[0]).evidence.unwrap();
    assert_eq!(first.positions, Some(("FL · FR".into(), "FR · FL".into())));
    assert!(first.tracking.is_empty() && first.channels.is_none());
    assert_eq!(first.baseline, expected);
    // A map can change as levels disappear or resume in reverse order.
    let mut missing = make(vec![], Some(["FR", "FL"]));
    missing.channels = None;
    let burst = settings_rows(&[
        make(vec![1., 1.], front),
        missing.clone(),
        make(vec![0., 1.], front),
        missing,
        make(vec![1., 0.], Some(["FR", "FL"])),
    ]);
    for event in &burst[..3] {
        let display = Record::live(FR, event).evidence.unwrap();
        assert!(display.positions.is_some() && display.channels.is_none());
    }
    assert_eq!(
        Record::live(FR, &burst[1]).evidence.unwrap().tracking[0].values[..2],
        expected
    );
    // The tracking quota expires independently. A retained position
    // or gain change still needs the new reference on the same reading.
    for missing_positions in [false, true] {
        let mut known = make(vec![0., 1.], front);
        known.gain = Some(1.);
        let mut gap = known.clone();
        if missing_positions {
            gap.map = None;
            gap.gain = Some(0.5);
        } else {
            gap.channels = None;
            gap.map = Some(vec!["FR".into(), "FL".into()]);
        }
        let mut samples = vec![known.clone(), gap, known.clone()];
        for index in 0..200 {
            known.gain = (index % 2 == 1).then_some(1.);
            samples.push(known.clone());
        }
        let retained = settings_rows(&samples);
        let event = retained.iter().find(|e| e.received == 43).unwrap();
        let row = Record::live(FR, event);
        assert!(row.fields.matches(if missing_positions { 1 } else { 6 }));
        assert!(!row.fields.matches(7) && !row.search.contains("suivi repris"));
        let display = row.evidence.unwrap();
        assert!(display.channels.is_none());
        assert_eq!(display.tracking[0].values[..2], expected);
        assert!(!display.identical.iter().any(|(key, _)| *key == "Canaux"));
    }
    // A level vector can also return on its own, in reverse order.
    for (map, by_side) in [(["4", "3"], true), (["FL", "FL"], false)] {
        let levels = |channels| Levels {
            map: Some(map.map(str::to_owned).to_vec()),
            channels,
            ..Default::default()
        };
        let events = settings_rows(&[
            levels(Some(vec![0., 1.])),
            levels(None),
            levels(Some(vec![1., 0.])),
        ]);
        let row = Record::live(FR, &events[1]);
        let reference = &row.evidence.as_ref().unwrap().tracking[0].values;
        if by_side {
            assert_eq!(reference, &expected);
        } else {
            assert_eq!(reference, &[("Canaux", "1× · 0×".into())]);
        }
        assert!(!row.cells[3].contains('→'));
    }
}

#[test]
fn channel_permutation_keeps_its_meaning_after_position_filter_expiry() {
    let first = Levels {
        channels: Some(vec![0., 0.5]),
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Default::default()
    };
    let mut current = first.clone();
    current.channels.as_mut().unwrap().reverse();
    let mut readings = vec![first];
    // The first permutation preserves levels by side. The next 200
    // change only positions, expiring that category on the first row.
    for _ in 0..=200 {
        current.map.as_mut().unwrap().reverse();
        readings.push(current.clone());
    }
    let entries = settings_rows(&readings);
    let rows = entries
        .iter()
        .map(|e| Rc::new(Record::live(FR, e)))
        .collect::<Vec<_>>();
    let (counts, channels) = matching(&rows, None, "", 5);
    assert_eq!(counts, [201, 0, 0, 0, 0, 1, 200, 0]);
    let [event] = channels.as_slice() else {
        panic!("expected one vector change")
    };
    assert!(event.key == Key::Change(42, PlaybackId(3)));
    assert!(!event.fields.matches(6));
    assert_eq!(event.order_by_rank(), Some(false));
    assert!(event.cells[3].contains("Ordre inversé, mêmes niveaux"));
    let display = event.evidence.as_ref().unwrap();
    assert!(display.channels.as_ref().unwrap().order.is_some());
    assert_eq!(
        display.receipt.supplemental,
        [Supplement {
            name: "Codes de position dans l’ordre reçu",
            previous: "FL · FR".into(),
            event: Some("FR · FL".into())
        }]
    );

    // Conversely, losing the channel filter must not turn the same
    // crossing into two straight arrows on the remaining position row.
    readings.truncate(2);
    let mut current = readings[1].clone();
    for _ in 0..200 {
        current.channels.as_mut().unwrap().reverse();
        readings.push(current.clone());
    }
    let entries = settings_rows(&readings);
    let event = Record::live(FR, &entries[0]);
    assert!(event.key == Key::Change(42, PlaybackId(3)));
    assert!(event.fields.matches(6) && !event.fields.matches(5));
    assert_eq!(event.order_by_rank(), Some(false));
}

#[test]
fn order_changes_without_levels_still_name_positions() {
    let a = Levels {
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Default::default()
    };
    let mut b = a.clone();
    b.map.as_mut().unwrap().reverse();
    let entries = settings_rows(&[a, b]);
    assert_eq!(entries.len(), 1);
    let row = Record::live(FR, &entries[0]);
    assert_eq!(row.cells[3], "Positions modifiées");
    assert!(row.fields.matches(6) && !row.fields.matches(5));
    let display = row.evidence.unwrap();
    assert_eq!(
        display.positions,
        Some(("FL · FR".into(), "FR · FL".into()))
    );
    assert!(display.receipt.supplemental.is_empty());

    let surround = |names: [&str; 3], value| Levels {
        map: Some(names.map(String::from).to_vec()),
        channels: Some(vec![1., 1., value]),
        ..Default::default()
    };
    let entries = settings_rows(&[
        surround(["FL", "FR", "FC"], 1.),
        surround(["FR", "FL", "FC"], 0.5),
    ]);
    let row = Record::live(EN, &entries[0]);
    assert!(row.fields.matches(6) && row.fields.matches(5));
    assert!(
        row.cells[3].contains("Positions changed") && row.cells[3].contains("Index 3 1× → 0.5×")
    );
    assert!(!row.cells[3].contains("Left"));
}

#[test]
fn mixed_reception_counts_once_and_keeps_context_under_each_filter() {
    let a = Levels {
        gain: Some(1.),
        ceiling: Some(10.),
        mute: Some(false),
        channels: Some(vec![0., 1.]),
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Default::default()
    };
    let b = Levels {
        gain: Some(0.),
        ceiling: Some(0.),
        mute: Some(true),
        channels: Some(vec![1., 0.]),
        ..a.clone()
    };
    let c = Levels {
        gain: Some(1.),
        ..b.clone()
    };
    let entries = settings_rows(&[a, b.clone(), b, c]);
    let rows = entries
        .iter()
        .map(|e| Rc::new(Record::live(FR, e)))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    assert_eq!(matching(&rows, None, "zen", 0).0, [2, 2, 1, 0, 1, 1, 0, 0]);
    for filter in [1, 2, 4, 5] {
        let (counts, shown) = matching(&rows, None, "réception 42", filter);
        assert_eq!(counts, [1, 1, 1, 0, 1, 1, 0, 0]);
        assert_eq!(shown.len(), 1);
        let caption = &shown[0].cells[3];
        for part in [
            "Gain et plafond à 0×",
            "Sourdine activée",
            "Gauche 0× → 1×",
            "Droite 1× → 0×",
        ] {
            assert!(caption.contains(part), "{caption}");
        }
        assert!(shown[0].details.contains("Gain   1× → 0×"));
        assert!(shown[0].details.contains("Plafond de mixage   10× → 0×"));
    }
    let facts = &rows[0].metadata()["comparison"];
    assert_eq!(
        facts["main"],
        json!(["Gain et plafond à 0×", "Sourdine activée"])
    );
    assert_eq!(facts["mute_text"], "En sourdine");
    assert_eq!(
        facts["notes"][0]["channels"],
        json!([["Gauche", "0×", "1×"], ["Droite", "1×", "0×"]])
    );
    assert!(
        rows[0]
            .search
            .contains("gain et plafond à 0× · en sourdine")
    );
    assert_eq!(rows[1].cells[1], "Flux #3");
    assert!(rows[1].cells[3].contains("Gain 0× → 1× · Sourdine maintenue · Plafond à 0×"));
    assert!(rows[1].details.contains("Avant 43 · Après 44"));
}

#[test]
fn mixed_rank_and_gain_keep_both_results_without_positions() {
    let events = settings_rows(&[(1., 1.), (0.5, 0.)].map(|(gain, second)| Levels {
        gain: Some(gain),
        channels: Some(vec![1., second]),
        ..Default::default()
    }));
    for (lang, gain, rank, unknown) in [
        (
            FR,
            "Gain 1× → 0,5×",
            "Rang 2 1× → 0×",
            "Positions indisponibles",
        ),
        (
            EN,
            "Gain 1× → 0.5×",
            "Index 2 1× → 0×",
            "Positions unavailable",
        ),
    ] {
        let rows = [Rc::new(Record::live(lang, &events[0]))];
        for filter in [0, 1, 5] {
            let (_, shown) = matching(&rows, None, "", filter);
            let caption = &shown[0].cells[3];
            assert!(caption.starts_with(gain), "{caption}");
            assert!(
                caption.contains(rank) && caption.contains(unknown),
                "{caption}"
            );
        }
    }
}

#[test]
fn mixed_event_retains_comparison_evidence_under_each_filter() {
    let first = Levels {
        gain: Some(1.),
        ceiling: Some(10.),
        mute: Some(false),
        channels: Some(vec![0., 0.5]),
        map: Some(vec!["FL".into(), "FR".into()]),
        ..Default::default()
    };
    let second = Levels {
        gain: Some(0.),
        ceiling: Some(0.),
        mute: Some(true),
        channels: Some(vec![0.5, 0.]),
        map: Some(vec!["FR".into(), "FL".into()]),
        ..Default::default()
    };
    let last = Levels {
        gain: Some(1.),
        ..second.clone()
    };
    let events = settings_rows(&[first.clone(), second.clone(), second.clone(), last]);
    let rows = events
        .iter()
        .map(|entry| Rc::new(Record::live(EN, entry)))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    for filter in [1, 2, 4, 5, 6] {
        let (_, shown) = matching(&rows, None, "#3", filter);
        assert!(Rc::ptr_eq(&shown[0], &rows[0]));
        let display = shown[0].evidence.as_ref().unwrap();
        assert!(display.identical.is_empty());
        assert_eq!(display.title, "5 settings changed together");
        assert!(shown[0].cells[3].contains("Order reversed, same levels"));
        assert!(display.channels.as_ref().unwrap().order.is_some());
        assert_eq!(
            display.receipt.supplemental[0].event.as_deref(),
            Some("FR · FL")
        );
    }
    let mut readings = vec![first, second.clone()];
    for index in 0..200 {
        let mut next = second.clone();
        next.channels = Some(vec![if index % 2 == 0 { 1. } else { 0. }, 0.]);
        readings.push(next);
    }
    let expired = settings_rows(&readings);
    let retained = Record::live(EN, &expired[0]);
    assert!(!retained.fields.matches(5) && retained.fields.matches(6));
    let display = retained.evidence.unwrap();
    assert!(display.channels.is_some() && display.positions.is_some());
    assert_eq!(display.title, "Several settings changed together");

    let gain = rows[1].evidence.as_ref().unwrap();
    assert_eq!(
        gain.identical,
        [
            ("Ceiling", "0×".into()),
            ("Mute", "On".into()),
            ("Channels", "0.5× · 0×".into()),
            ("Positions", "Right · Left".into())
        ]
    );
    assert!(rows[1].details.contains("Before 43 · After 44"));
}

#[test]
fn inspector_distinguishes_tiny_changes_and_never_infers_mute_or_cause() {
    let event = settings_rows(&[10., 0.5].map(|ceiling| Levels {
        gain: Some(0.5),
        ceiling: Some(ceiling),
        mute: Some(false),
        channels: Some(vec![1., 1.]),
        ..Default::default()
    }));
    let row = Record::live(FR, &event[0]);
    let overview = row.evidence.unwrap();
    assert_eq!(overview.title, "Le plafond baisse");
    assert_eq!(
        overview.identical,
        [
            ("Gain", "0,5×".into()),
            ("Sourdine", "Désactivée".into()),
            ("Canaux", "1× · 1×".into())
        ]
    );
    assert_eq!(overview.missing, [("Positions", "Inconnues")]);
    let receipt = &overview.receipt;
    assert_eq!(
        (receipt.previous, receipt.event, receipt.connection),
        (41, 42, 1)
    );
    assert!(!receipt.gap());
    assert!(receipt.supplemental.is_empty());
    let date = glib::DateTime::from_local(2026, 12, 9, 10, 0, 0.).unwrap();
    let comparison = event[0].comparison.as_ref().unwrap();
    let mut long = Receipt::new(EN, comparison, Some(&date));
    assert_eq!(long.date, "December 9, 2026");
    long.event = u64::MAX;
    assert!(long.gap());
    long.previous = u64::MAX - 1;
    assert!(!long.gap());
    assert_eq!(
        Receipt::new(FR, comparison, Some(&date)).date,
        "9 décembre 2026"
    );
    assert_eq!(Receipt::new(FR, comparison, None).date, "Inconnue");
    assert!(row.search.contains("avant 41") && row.search.contains("nº 42"));
    let rows = settings_rows(&[0.25001, 0.25002, 0.].map(|gain| Levels {
        gain: Some(gain),
        mute: (gain == 0.).then_some(false),
        ..Default::default()
    }));
    let row = Record::live(FR, &rows[0]);
    assert_eq!(row.cells[3], "Gain 0,25001× → 0,25002×");
    assert!(
        row.evidence
            .unwrap()
            .missing
            .contains(&("Sourdine", "Inconnue"))
    );
    assert!(row.details.contains("Origine inconnue"));
    assert!(row.search.contains("zen") && row.search.contains("#3"));
    let row = Record::live(EN, &rows[1]);
    assert!(row.details.contains("→ 0×") && row.search.contains("unmuted"));
    assert!(row.details.contains("Origin unknown"));
}

#[test]
fn imported_rows_keep_typed_keys_separate_from_their_titles() {
    let entry = HistoryEntry {
        key: HistoryKey::AppName("A&B".into()),
        title: "Chromium".into(),
        gain: Some(0.35),
        mute: Some(true),
    };
    let row = Record::imported(EN, 0, &entry);
    assert!(row.details.contains("Historical gain   0.35×  ·  Muted"));
    assert!(row.details.contains("application.name:A&B"));
    let facts = row.imported.as_ref().unwrap();
    assert_eq!(facts.key, "application.name:A&B");
    assert_eq!(facts.gain, "0.35×");
    assert_eq!(facts.mute, "Muted");
    assert!(row.cells[0].is_empty() && row.cells[1].is_empty());
    assert!(row.search.contains("application.name:a&b"));
    assert!(!row.details.contains("Playback"));
    assert!(row.key != Key::Change(0, PlaybackId(1)));
}

#[test]
fn hash_number_matches_only_the_live_opening_in_scope_and_counts() {
    let mut e = settings_rows(&[1., 0.25].map(|gain| Levels {
        gain: Some(gain),
        ..Default::default()
    }))
    .pop()
    .unwrap();
    let scope = e.app.unwrap();
    let overflow = "#18446744073709551616";
    e.remap_demo_opening(PlaybackId(1));
    let first = Rc::new(Record::live(FR, &e));
    e.remap_demo_opening(PlaybackId(11));
    e.label = format!("Zen #4 {overflow}").into();
    let second = Rc::new(Record::live(FR, &e));
    let rows = [first, second];
    for app in [None, Some(scope)] {
        for query in ["#1", "  #01  "] {
            let (counts, shown) = matching(&rows, app, query, 1);
            assert_eq!(counts, [1, 1, 0, 0, 0, 0, 0, 0]);
            assert!(shown[0].key == rows[0].key);
        }
        assert!(matching(&rows, app, "#11", 0).1[0].key == rows[1].key);
        for query in ["#4", "#42", overflow] {
            let (counts, shown) = matching(&rows, app, query, 0);
            assert_eq!(counts, [0; 8]);
            assert!(shown.is_empty());
        }
        for query in ["4", "Zen", "Réception 42", "#"] {
            assert_eq!(matching(&rows, app, query, 0).1.len(), 2);
        }
        assert_eq!(matching(&rows, app, "Zen #4", 0).1.len(), 1);
    }
    let imported = HistoryEntry {
        key: HistoryKey::AppName(overflow.into()),
        title: "Session #11".into(),
        gain: None,
        mute: None,
    };
    let imports = [Rc::new(Record::imported(EN, 0, &imported))];
    for query in ["#1", overflow] {
        assert_eq!(matching(&imports, None, query, 0).1.len(), 1);
    }
}

#[test]
fn unchanged_settings_refer_to_the_selected_reception() {
    let readings = [
        (1., 10., false),
        (0.25, 10., false),
        (0., 0., true),
        (1., 0., true),
        (1., 10., false),
    ]
    .map(|(gain, ceiling, mute)| Levels {
        gain: Some(gain),
        ceiling: Some(ceiling),
        mute: Some(mute),
        ..Default::default()
    });
    let entries = settings_rows(&readings);
    for (lang, plain, muted, alias) in [
        (
            FR,
            "À cette réception : plafond de 10× · Sans sourdine",
            "À cette réception : en sourdine · plafond de 0×",
            "toujours en sourdine",
        ),
        (
            EN,
            "At this reception: ceiling 10× · Unmuted",
            "At this reception: muted · ceiling 0×",
            "still muted",
        ),
    ] {
        let selected = Rc::new(Record::live(lang, &entries[2]));
        let earlier = Record::live(lang, &entries[0]);
        let later = Rc::new(Record::live(lang, &entries[3]));
        assert!(earlier.search.contains(&plain.to_lowercase()));
        assert!(selected.search.contains(&muted.to_lowercase()));
        assert!(!selected.cells[3].to_lowercase().contains(alias));
        let shown = [later, selected.clone()];
        assert_eq!(selection(&shown, Some(selected.key), false), Some(1));
        assert_eq!(matching(&shown, None, alias, 0).1.len(), 1);
    }
}

#[test]
fn scoped_history_uses_application_ids_even_for_identical_labels() {
    use volume_scout_core::{Catalog, IdentityId};
    let catalog = Catalog::new([
        (IdentityId(1), "Radio".into()),
        (IdentityId(2), "Radio".into()),
    ])
    .unwrap();
    let mut apps = catalog.applications();
    let a = apps.next().unwrap();
    let b = apps.next().unwrap();
    let mut e = demo_entries().pop().unwrap();
    e.label = a.label.into();
    e.app = Some(a.id);
    let row = Record::live(EN, &e);
    let rows = [Rc::new(Record::live(EN, &e))];
    assert_eq!(matching(&rows, Some(a.id), "radio", 0).0[0], 1);
    assert_eq!(matching(&rows, Some(b.id), "radio", 0).0[0], 0);
    assert_eq!(matching(&rows, Some(a.id), "missing", 0).0[0], 0);
    assert!(row.in_scope(Some(a.id)));
    assert!(!row.in_scope(Some(b.id)));
    assert!(row.in_scope(None));
    let exact = format!("#{}", e.opening.0);
    let expected = Some(format!("{} · Playback #{}", a.label, e.opening.0));
    assert_eq!(common_identity(None, &exact, &rows), expected);
    assert_eq!(common_identity(Some(a.id), "", &rows), expected);
    assert_eq!(common_identity(Some(a.id), "Radio", &rows), expected);
    assert!(common_identity(None, "", &rows).is_none());
    assert!(common_identity(Some(a.id), "", &[]).is_none());
    let mut other = e.clone();
    other.opening = PlaybackId(e.opening.0 + 1);
    other.received += 1;
    let openings = [rows[0].clone(), Rc::new(Record::live(EN, &other))];
    assert!(common_identity(Some(a.id), "", &openings).is_none());
    let (_, subset) = matching(&openings, Some(a.id), &exact, 0);
    assert_eq!(common_identity(Some(a.id), &exact, &subset), expected);
    assert!(common_identity(None, "Radio", &rows).is_none());
    // Simulate a burst, the next filtered subset, and a late rename.
    e.app = Some(b.id);
    e.received += 1;
    let burst = [rows[0].clone(), Rc::new(Record::live(EN, &e))];
    assert!(common_identity(None, &exact, &burst).is_none());
    assert!(common_identity(Some(a.id), "", &burst).is_none());
    assert!(common_identity(None, &exact, &burst[1..]).is_some());
    e.app = Some(a.id);
    e.label = "Radio 2".into();
    let renamed = [rows[0].clone(), Rc::new(Record::live(EN, &e))];
    assert!(common_identity(None, &exact, &renamed).is_none());
    assert!(common_identity(Some(a.id), "", &renamed).is_none());
    e.app = None;
    assert!(!Record::live(EN, &e).in_scope(Some(a.id)));
    let imported = HistoryEntry {
        key: HistoryKey::AppName("Radio".into()),
        title: b.label.into(),
        gain: Some(0.5),
        mute: None,
    };
    assert!(!Record::imported(EN, 0, &imported).in_scope(Some(b.id)));
}

#[test]
fn one_reception_can_match_either_filter_then_only_the_surviving_field() {
    let mut entry = settings_rows(&[(1., 10.), (0., 0.5)].map(|(gain, ceiling)| Levels {
        gain: Some(gain),
        ceiling: Some(ceiling),
        ..Default::default()
    }))
    .pop()
    .unwrap();
    let both = Record::live(FR, &entry);
    assert!(both.fields.matches(1) && both.fields.matches(2));
    assert!(both.details.contains("Gain   1× → 0×"));
    assert!(both.details.contains("Plafond de mixage   10× → 0,5×"));
    assert!(both.search.contains("plafond"));
    entry.gain = None;
    let ceiling = Record::live(EN, &entry);
    assert!(both.key == ceiling.key && both.fields != ceiling.fields);
    assert!(!ceiling.fields.matches(1) && ceiling.fields.matches(2));
    assert_eq!(ceiling.cells[3], "Ceiling 10× → 0.5×");
    assert!(!ceiling.search.contains("gain"));
    assert!(ceiling.details.contains("Mixing ceiling"));
    let expected = [Supplement {
        name: "Gain",
        previous: "1×".into(),
        event: Some("0×".into()),
    }];
    assert_eq!(ceiling.evidence.unwrap().receipt.supplemental, expected);
    let initial = Levels {
        gain: Some(1.),
        ceiling: Some(10.),
        ..Default::default()
    };
    let later = Levels {
        gain: Some(0.),
        ceiling: Some(0.5),
        ..Default::default()
    };
    let mut levels = vec![initial, later.clone()];
    for i in 0..200 {
        levels.push(Levels {
            gain: Some(if i % 2 == 0 { 1. } else { 0. }),
            ..later.clone()
        });
    }
    let first = Record::live(EN, &settings_rows(&levels)[0]);
    assert!(!first.fields.gain && first.fields.ceiling && !first.search.contains("gain"));
    assert_eq!(first.evidence.unwrap().receipt.supplemental, expected);

    let mut mixed = settings_rows(&[
        Levels {
            gain: Some(1.),
            ceiling: Some(10.),
            mute: Some(false),
            channels: Some(vec![0., 1.]),
            map: Some(vec!["3".into(), "4".into()]),
            floor: Some(0.),
            locked: Some(false),
            soft_mute: Some(true),
            ..Default::default()
        },
        Levels {
            gain: Some(0.),
            ceiling: Some(0.5),
            mute: Some(true),
            channels: Some(vec![1., 0.]),
            map: Some(vec!["4".into(), "3".into()]),
            floor: Some(0.),
            locked: Some(true),
            soft_channels: Some(vec![0., 0.1234567]),
            ..Default::default()
        },
    ])
    .pop()
    .unwrap();
    mixed.ceiling = None;
    mixed.settings = Settings::default();
    let retained = Record::live(EN, &mixed);
    assert!(
        !retained.fields.matches(2)
            && !retained.fields.matches(4)
            && !retained.fields.matches(5)
            && !retained.fields.matches(6)
    );
    let display = retained.evidence.unwrap();
    let actual = display
        .receipt
        .supplemental
        .iter()
        .map(|x| (x.name, x.previous.as_str(), x.event.as_deref()))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            ("Position codes in received order", "3 · 4", Some("4 · 3")),
            ("Ceiling", "10×", Some("0.5×")),
            ("Mute", "Off", Some("On")),
            ("Channels", "0× · 1×", Some("1× · 0×")),
            ("Floor", "0×", None),
            ("Volume lock", "Off", Some("On")),
            ("Software mute", "On", Some("Unknown")),
            ("Software channels", "Unknown", Some("0× · 0.1234567×")),
        ]
    );
    assert!(!retained.search.contains("ceiling") && !retained.search.contains("0.1234567"));
}

fn stereo_entry() -> Entry {
    use volume_scout_observer::{LinkState, NodeKind};
    let mut after = crate::demo::Demo::new(EN)
        .take()
        .unwrap()
        .snapshot
        .connections
        .into_values()
        .find(|view| view.destinations.len() == 1 && view.destinations[0].links.len() == 2)
        .unwrap();
    let dest = &mut after.destinations[0];
    dest.node.kind = NodeKind::Sink;
    dest.node.name = Some("USB Audio Speakers".into());
    for (link, channel) in dest.links.iter_mut().zip(["FL", "FR"]) {
        link.state = LinkState::Unknown;
        link.output.channel = Some(channel.into());
        link.input.channel = Some(channel.into());
    }
    let mut before = after.clone();
    before.destinations[0].links.pop();
    let mut entry = demo_entries().pop().unwrap();
    entry.opening = PlaybackId(5);
    entry.received = 111;
    entry.comparison = None;
    entry.gain = None;
    entry.path = Some((before, after));
    entry
}

fn check_stereo_evidence(mut entry: Entry) {
    let record = live(FR, &entry);
    let links = &record["links"];
    assert_eq!(links["kind"], "change");
    assert_eq!(links["event"], 111);
    assert!(links.get("previous").is_none());
    assert!(links["interrupted_at"].is_null() && links["resumed_at"].is_null());
    assert!(links["date"].as_str().is_some_and(|d| !d.is_empty()));
    assert_eq!(links["before_count"], 1);
    assert_eq!(links["after_count"], 2);
    assert_eq!(links["destinations"].as_array().unwrap().len(), 1);
    let dest = &links["destinations"][0];
    assert_eq!(dest["before"], "Sortie logique · USB Audio Speakers");
    assert_eq!(dest["before"], dest["after"]);
    let items = dest["occurrences"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let (added, kept) = (&items[0], &items[1]);
    assert_eq!(added["kind"], "added");
    assert_eq!(added["summary"], "FR ajoutée · État inconnu");
    assert!(added["before"].is_null());
    assert_eq!(added["after"]["output"]["label"], "FR [3]");
    assert_eq!(added["after"]["input"]["number"], 4);
    assert_eq!(added["after"]["state"], "unknown");
    assert_eq!(kept["kind"], "kept");
    assert_eq!(kept["summary"], "FL conservée · État inconnu");
    assert_eq!(kept["before"], kept["after"]);
    assert_eq!(kept["before"]["output"]["label"], "FL [1]");
    assert_eq!(kept["before"]["input"]["label"], "FL [2]");
    for term in [
        "fr ajoutée",
        "fl conservée",
        "fr [3] → fr [4]",
        "réception 111",
        "usb audio speakers",
    ] {
        assert!(record["search"].as_str().unwrap().contains(term), "{term}");
    }
    // Even a correction with identical visible numbers must invalidate
    // the cached record when it refers to another endpoint.
    let (_, after) = entry.path.as_mut().unwrap();
    let first = &mut after.destinations[0].links[1];
    first.output.id.generation += 1;
    first.link.output.port = first.output.id;
    let corrected = live(FR, &entry);
    assert_eq!(corrected["search"], record["search"]);
    assert_ne!(corrected["links"], record["links"]);

    let (mut before, mut after) = entry.path.take().unwrap();
    // A renamed destination and renegotiation are still the same route.
    let b = &mut after.destinations[0];
    b.node.name = Some("Renamed".into());
    b.links[0].link.id.generation += 1;
    b.links[0].output.channel = None;
    b.links[0].state = volume_scout_observer::LinkState::Active;
    entry.path = Some((before.clone(), after.clone()));
    let record = live(EN, &entry);
    let dest = &record["links"]["destinations"][0];
    assert_eq!(dest["after"], "Logical output · Renamed");
    let kept = &dest["occurrences"][1];
    assert_eq!(kept["kind"], "kept");
    assert_eq!(kept["before"]["output"]["label"], "FL [1]");
    assert_eq!(kept["after"]["output"]["label"], "Port 1");
    assert_eq!(kept["before"]["state"], "unknown");
    assert_eq!(kept["after"]["state"], "active");
    for term in [
        "usb audio speakers",
        "renamed",
        "port 1",
        "state unknown → active",
    ] {
        assert!(record["search"].as_str().unwrap().contains(term), "{term}");
    }
    // Same count, same channel, same serial, different port incarnation.
    after = before.clone();
    let link = &mut after.destinations[0].links[0];
    link.input.id.generation += 1;
    link.link.input.port = link.input.id;
    entry.path = Some((before.clone(), after));
    let record = live(EN, &entry);
    let items = &record["links"]["destinations"][0]["occurrences"];
    assert_eq!(record["change"], "Links\nPorts changed");
    assert_eq!(items[0]["kind"], "added");
    assert_eq!(items[0]["after"]["input"]["number"], 3);
    assert_eq!(items[1]["kind"], "removed");
    assert_eq!(items[1]["before"]["input"]["number"], 2);
    assert!(items[1]["after"].is_null());
    // Homonymous nodes with the same serial must remain separate.
    let mut other = before.destinations[0].clone();
    other.node.id.generation += 1;
    other.links[0].input.node = other.node.id;
    other.links[0].link.input.node = other.node.id;
    let mut twins = before.clone();
    twins.destinations.push(other);
    entry.path = Some((before.clone(), twins));
    let record = live(EN, &entry);
    let groups = record["links"]["destinations"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_ne!(groups[0]["id"], groups[1]["id"]);
    assert_eq!(groups[0]["after"], groups[1]["after"]);
    assert_eq!(groups[0]["occurrences"][0]["kind"], "kept");
    assert_eq!(groups[1]["occurrences"][0]["kind"], "added");

    // Preserve multiplicity and avoid inventing a state transition when
    // the same parallel observations are enumerated in another order.
    let mut parallel = before.destinations[0].links[0].clone();
    parallel.link.id.generation += 1;
    parallel.state = volume_scout_observer::LinkState::Active;
    before.destinations[0].links.push(parallel.clone());
    let mut after = before.clone();
    after.destinations[0].links.reverse();
    parallel.link.id.generation += 1;
    after.destinations[0].links.push(parallel);
    entry.path = Some((before, after));
    let record = live(EN, &entry);
    let items = record["links"]["destinations"][0]["occurrences"]
        .as_array()
        .unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["kind"], "added");
    assert_eq!(items[0]["after"]["state"], "active");
    for kept in &items[1..] {
        assert_eq!(kept["kind"], "kept");
        assert_eq!(kept["before"], kept["after"]);
    }
}

#[test]
fn links_keep_the_receipt_and_break_when_search_hides_both_markers() {
    use volume_scout_observer::{Connections, Coverage};
    let empty = Connections {
        coverage: Coverage::Ready,
        destinations: vec![],
    };
    let mut entry = stereo_entry();
    entry.path = None;
    entry.received = 301;
    entry.marker = Some(Marker::Interrupted);
    entry.interrupted_at = Some(301);
    let interrupted = Record::live(FR, &entry);
    assert!(interrupted.fields.matches(3) && !interrupted.fields.matches(1));
    assert!(interrupted.details.contains("Réception 301"));
    let cut = interrupted.metadata();
    assert_eq!(cut["links"]["kind"], "interrupted");
    assert_eq!(cut["links"]["event"], 301);
    assert!(cut["links"]["before_count"].is_null() && cut["links"]["after_count"].is_null());
    assert_eq!(cut["links"]["destinations"], json!([]));
    assert!(!interrupted.details.contains("Aucune liaison visible"));
    entry.received = 302;
    entry.resumed_at = Some(302);
    entry.marker = Some(Marker::Resumed(empty.clone()));
    let resumed = Record::live(FR, &entry);
    assert_eq!(filter_names(FR)[7], "Suivi des réglages");
    assert_eq!(filter_names(EN)[7], "Settings tracking");
    assert!(!interrupted.fields.matches(7));
    assert!(resumed.fields.matches(3) && !resumed.fields.matches(7));
    assert!(resumed.details.contains("Aucune liaison visible"));
    let recovery = resumed.metadata();
    assert_eq!(recovery["links"]["kind"], "resumed");
    assert!(recovery["links"]["before_count"].is_null());
    assert_eq!(recovery["links"]["after_count"], 0);
    assert_eq!(recovery["links"]["interrupted_at"], 301);
    assert_eq!(recovery["links"]["resumed_at"], 302);
    assert!(!resumed.details.contains("Avant"));
    let frame = crate::demo::Demo::new(EN).take().unwrap();
    let mut mixed = frame
        .snapshot
        .connections
        .into_values()
        .find(|view| view.destinations.len() == 1 && view.destinations[0].links.len() == 2)
        .unwrap();
    mixed.destinations[0].links[0].state = volume_scout_observer::LinkState::Unknown;
    entry.marker = Some(Marker::Resumed(mixed));
    for (lang, query) in [
        (FR, "Observé · États différents"),
        (EN, "Observed · Mixed states"),
    ] {
        let row = Rc::new(Record::live(lang, &entry));
        assert!(row.details.contains(query));
        let record = row.metadata();
        let items = record["links"]["destinations"][0]["occurrences"]
            .as_array()
            .unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item["kind"] == "observed"
            && item["before"].is_null()
            && !item["after"].is_null()));
        assert_eq!(matching(&[row], None, query, 3).1.len(), 1);
    }
    entry.received = 304;
    entry.marker = None;
    entry.path = Some((empty.clone(), empty));
    let change = Record::live(FR, &entry);
    let query = "réception 304";
    assert!(!interrupted.search.contains(query) && !resumed.search.contains(query));
    assert!(change.search.contains(query) && change.fields.matches(3));
    assert!(change.cells[3].contains("Après reprise"));
    assert!(change.details.contains("réception 301"));
    assert!(change.details.contains("réception 302"));
    let en = Record::live(EN, &entry);
    assert!(en.details.contains("Reception 304"));
    assert!(en.details.contains("Observation interrupted at 301"));
    assert!(en.details.contains("Resumed at 302"));
    // A technical withdrawal can correct the recovery number in place.
    entry.resumed_at = Some(303);
    let repaired = Record::live(EN, &entry);
    assert!(repaired.key == en.key && repaired.fields != en.fields);
    assert!(repaired.details.contains("Resumed at 303"));
    assert_eq!(repaired.metadata()["links"]["resumed_at"], 303);
    assert!(!repaired.search.contains("resumed at 302"));
    // The original recovery may be withdrawn after the first safe
    // comparison has itself expired. Never keep stale cached details.
    entry.resumed_at = None;
    let redacted = Record::live(EN, &entry);
    assert!(redacted.key == en.key && redacted.fields != en.fields);
    assert!(redacted.cells[3].contains("After resumption"));
    assert!(redacted.details.contains("Observation interrupted at 301"));
    assert!(!redacted.details.contains("Resumed at 302"));
    assert_eq!(redacted.metadata()["links"]["resumed_at"], Value::Null);
    assert_eq!(redacted.metadata()["links"]["interrupted_at"], 301);
}

#[test]
fn simultaneous_path_rows_have_distinct_cache_and_selection_keys() {
    let mut entry = stereo_entry();
    check_stereo_evidence(entry.clone());
    let first = Rc::new(Record::live(EN, &entry));
    entry.opening = PlaybackId(entry.opening.0 + 1);
    let second = Rc::new(Record::live(FR, &entry));
    assert!(first.key != second.key);
    assert!(first.fields.matches(3) && !first.fields.matches(1));
    assert!(second.search.contains("liaisons") && !second.search.contains("sourdine"));
    let rows = [second.clone(), first.clone()];
    assert_eq!(selection(&rows, Some(first.key), false), Some(1));
    assert_eq!(selection(&rows[..1], Some(first.key), false), None);
    assert_eq!(selection(&rows[1..], Some(second.key), false), None);
    assert_eq!(selection(&rows, None, false), Some(0));
}

#[test]
fn metadata_preserves_zero_and_unknown_separately_and_keeps_reception_order() {
    let entries = settings_rows(&[(1., 10., false), (0., 0.5, true)].map(
        |(gain, ceiling, mute)| Levels {
            gain: Some(gain),
            ceiling: Some(ceiling),
            mute: Some(mute),
            ..Default::default()
        },
    ));
    let record = live(FR, &entries[0]);
    assert_eq!(
        record["filters"],
        json!([true, true, false, true, false, false, false])
    );
    assert_eq!(record["playback"], "Flux #3");
    assert_eq!(record.get("links"), Some(&Value::Null));
    assert!(record["imported"].is_null());
    let facts = &record["comparison"];
    let receipt = &facts["receipt"];
    assert_eq!(receipt["previous"], 41);
    assert_eq!(receipt["event"], 42);
    assert_eq!(receipt["gap"], false);
    let pairs = &facts["pairs"];
    assert_eq!(pairs[0]["setting"], "gain");
    assert_eq!(pairs[0]["values"], json!([1., 0.]));
    assert_eq!(pairs[0]["to"], "0×");
    assert_eq!(pairs[1]["setting"], "ceiling");
    assert_eq!(pairs[1]["to"], "0,5×");
    assert_eq!(pairs[1].get("values"), Some(&Value::Null));
    assert_eq!(pairs[2]["setting"], "mute");
    assert_eq!(pairs[2]["values"], json!([false, true]));
    assert!(facts["channels"].is_null());
    let mut legacy = HistoryEntry {
        key: HistoryKey::AppName("#3".into()),
        title: "Radio".into(),
        gain: Some(0.),
        mute: None,
    };
    let saved = imported(EN, 0, &legacy);
    assert_eq!(saved["imported"]["gain"], "0×");
    assert_eq!(saved.get("links"), Some(&Value::Null));
    assert_eq!(saved["imported"]["mute"], "Mute unknown");
    assert!(saved["comparison"].is_null());
    legacy.gain = None;
    assert_eq!(imported(EN, 1, &legacy)["imported"]["gain"], EN.level(None));
}

#[test]
fn semantic_fields_follow_the_reading_independently_of_localized_pairs() {
    fn check(rows: &Value, pairs: &Value, ids: &[&str]) {
        let rows = rows.as_array().unwrap();
        let pairs = pairs.as_array().unwrap();
        assert_eq!(rows.len(), pairs.len());
        assert_eq!(rows.len(), ids.len());
        for ((field, pair), id) in rows.iter().zip(pairs).zip(ids) {
            assert_eq!(field["id"], *id);
            assert_eq!(field["name"], pair[0]);
            assert_eq!(field["value"], pair[1]);
            assert!(field["unknown"].is_string());
            if *id != "mute" {
                assert_eq!(field.get("mute"), Some(&Value::Null));
            }
        }
    }

    let gain_only = |gain| Levels {
        gain: Some(gain),
        ..Default::default()
    };
    let known = |gain, muted| Levels {
        ceiling: Some(0.5),
        mute: Some(muted),
        channels: Some(vec![0., 1.]),
        map: Some(vec!["FR".into(), "FL".into()]),
        ..gain_only(gain)
    };
    let events = settings_rows(&[
        gain_only(1.),
        gain_only(0.),
        known(1., false),
        known(0., false),
        gain_only(0.),
        known(0., true),
    ]);
    assert_eq!(events.len(), 5);
    for lang in [EN, FR] {
        let comparison = |index: usize| live(lang, &events[index])["comparison"].take();
        let missing = comparison(0);
        let raw = ["ceiling", "mute", "channels", "map"];
        let sides = ["ceiling", "mute", "left", "right", "map"];
        check(&missing["missing_fields"], &missing["missing"], &raw);
        assert_eq!(missing["missing_fields"][1].get("mute"), Some(&Value::Null));
        for row in missing["missing_fields"].as_array().unwrap() {
            assert_eq!(row["value"], row["unknown"]);
        }
        let initial = comparison(1);
        check(&initial["baseline_fields"], &initial["baseline"], &sides);
        assert_eq!(initial["baseline_fields"][1]["mute"], false);
        assert_eq!(initial["baseline_fields"][2]["value"], "1×");
        let stable = comparison(2);
        check(&stable["identical_fields"], &stable["identical"], &raw);
        assert_eq!(stable["identical_fields"][1]["mute"], false);
        let gap = comparison(3);
        let last = &gap["tracking"][0];
        check(&last["fields"], &last["values"], &raw);
        assert_eq!(last["fields"][1]["mute"], false);
        let recovery = comparison(4);
        let new = &recovery["tracking"][0];
        check(&new["fields"], &new["values"], &sides);
        assert_eq!(new["fields"][1]["mute"], true);
    }
    let gap = live(FR, &events[3]);
    assert_eq!(
        gap["comparison"]["tracking"][0]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["unknown"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Inconnu", "Inconnue", "Inconnus", "Inconnues"]
    );
}
