//! Review status and ticks on comments (#244): Acrobat's state replies read, folded into the
//! comments they answer, and written as Acrobat writes them.

use crate::common::saved::Saved;
use crate::common::seeds;

use limarepdf_core::{AnnotKind, Pdf, ReviewState};
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};

fn text(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

fn nums(v: &[f32]) -> Object {
    v.iter().map(|&x| x.into()).collect::<Vec<Object>>().into()
}

/// One 300 × 200 page.
fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// Adds an annotation of `subtype` with `extra` entries to the page's `/Annots`.
fn add(p: &mut Pdf, subtype: &str, extra: Dictionary) -> ObjectId {
    let mut d = dictionary! {
        "Type" => "Annot", "Subtype" => subtype, "Rect" => nums(&[10.0, 170.0, 30.0, 190.0]),
    };
    for (k, v) in extra {
        d.set(k, v);
    }
    let id = p.doc.add_object(d);
    let pg = p.page_ids()[0];
    let pd = p.doc.get_dictionary_mut(pg).unwrap();
    let mut annots = (pd.get(b"Annots").ok())
        .and_then(|a| a.as_array().ok())
        .cloned()
        .unwrap_or_default();
    annots.push(id.into());
    pd.set("Annots", annots);
    id
}

/// A state reply to `to`, as Acrobat writes one (pdf.js's `ZapfDingbats.pdf` has this one's
/// shape): a hidden note with its state and model as strings.
fn state(p: &mut Pdf, to: ObjectId, model: &str, state: &str, who: &str, when: &str) -> ObjectId {
    add(
        p,
        "Text",
        dictionary! {
            "IRT" => to,
            "State" => text(state),
            "StateModel" => text(model),
            "T" => text(who),
            "Contents" => text(&format!("{state} angett av {who}")),
            "Name" => "Comment",
            "F" => 30,
            "M" => text(when),
        },
    )
}

/// A note by Sam, as another app wrote it.
fn note(p: &mut Pdf) -> ObjectId {
    add(
        p,
        "Text",
        dictionary! { "Contents" => text("Check the figures"), "T" => text("Sam"), "F" => 28 },
    )
}

/// What `a`'s status says, newest first: the state, who set it and when.
fn said(a: &limarepdf_core::Annot) -> Vec<(ReviewState, &str, &str)> {
    (a.status.iter())
        .map(|s| (s.state, s.by.as_str(), s.date.as_str()))
        .collect()
}

/// Acrobat's state replies are a comment's status and ticks, not replies: each listing
/// leaves them out and gives the comment what they say.
#[test]
fn an_acrobat_state_reply_is_read_as_the_comments_status() {
    let mut p = page();
    let n = note(&mut p);
    state(&mut p, n, "Marked", "Unmarked", "Jonas", "D:20240305140000");
    state(&mut p, n, "Review", "Accepted", "Bob", "D:20240305150000");
    let real = add(
        &mut p,
        "Text",
        dictionary! { "IRT" => n, "Contents" => text("Done"), "T" => text("Bob"), "F" => 30 },
    );
    // One answering a comment the file doesn't have says nothing, and isn't listed either.
    let gone = (999, 0);
    state(&mut p, gone, "Review", "Rejected", "Eve", "D:20240306");
    seeds::pdf(&p);
    let listed = |a: &[limarepdf_core::Annot]| a.iter().map(|a| a.id).collect::<Vec<_>>();
    let all = p.annotations();
    assert_eq!(listed(&all), [n, real]);
    let page = p.page_annotations(0).unwrap();
    assert_eq!(listed(&page), [n, real]);
    let one = p.annotation(n).unwrap();
    let accepted = (ReviewState::Accepted, "Bob", "2024-03-05 15:00");
    for a in [&all[0], &page[0], &one] {
        assert_eq!(said(a), [accepted]);
        assert!(a.ticked_by.is_empty());
    }
    assert!(all[1].status.is_empty(), "a reply has no status of its own");
}

/// `/State` and `/StateModel` as names are read as strings are; a model left out is the
/// one its state belongs to.
#[test]
fn states_written_as_names_are_read_too() {
    let mut p = page();
    let n = note(&mut p);
    add(
        &mut p,
        "Text",
        dictionary! {
            "IRT" => n, "State" => "Completed", "StateModel" => "Review", "T" => text("Ann"),
            "M" => text("D:20240305140000"), "F" => 30,
        },
    );
    add(
        &mut p,
        "Text",
        dictionary! { "IRT" => n, "State" => "Marked", "T" => text("Ann"), "F" => 30 },
    );
    let a = p.annotation(n).unwrap();
    let completed = (ReviewState::Completed, "Ann", "2024-03-05 14:00");
    assert_eq!(said(&a), [completed]);
    assert_eq!(a.ticked_by, ["Ann"]);
    assert_eq!(p.annotations().len(), 1);
}

/// The newest state by its date is the status, then the later in the file; the earlier
/// ones follow, newest first.
#[test]
fn the_newest_state_is_the_status() {
    let mut p = page();
    let n = note(&mut p);
    state(&mut p, n, "Review", "Rejected", "Ann", "D:20240305160000");
    state(&mut p, n, "Review", "Accepted", "Bob", "D:20240305150000");
    state(&mut p, n, "Review", "Cancelled", "Cy", "D:20240305160000");
    state(&mut p, n, "Review", "None", "Dee", "D:20240301090000");
    let a = p.annotation(n).unwrap();
    assert_eq!(
        said(&a),
        [
            (ReviewState::Cancelled, "Cy", "2024-03-05 16:00"),
            (ReviewState::Rejected, "Ann", "2024-03-05 16:00"),
            (ReviewState::Accepted, "Bob", "2024-03-05 15:00"),
            (ReviewState::None, "Dee", "2024-03-01 09:00"),
        ]
    );
}

/// A tick is its maker's own: each name's newest Marked or Unmarked says whether it ticked.
#[test]
fn each_name_has_its_own_tick() {
    let mut p = page();
    let n = note(&mut p);
    state(&mut p, n, "Marked", "Marked", "Bob", "D:20240305140000");
    state(&mut p, n, "Marked", "Marked", "Ann", "D:20240305150000");
    state(&mut p, n, "Marked", "Unmarked", "Bob", "D:20240305160000");
    let a = p.annotation(n).unwrap();
    assert_eq!(a.ticked_by, ["Ann"]);
    assert!(a.status.is_empty(), "a tick isn't a status");
}

/// The state reply LimarePDF writes for a status, in the saved file.
fn written(saved: &Saved) -> Vec<Dictionary> {
    (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.has(b"State"))
        .cloned()
        .collect()
}

fn string(d: &Dictionary, key: &[u8]) -> String {
    String::from_utf8_lossy(d.get(key).unwrap().as_str().unwrap()).into_owned()
}

/// Setting a status writes one state reply as Acrobat does, each change one more and
/// nothing when it is unchanged; the saved file reads back with it.
#[test]
fn setting_a_status_writes_a_state_reply_as_acrobat_does() {
    let mut p = page();
    let n = (p.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Check", "Sam")).unwrap();
    let first = p.set_status(n, ReviewState::Accepted, "Bob").unwrap();
    assert!(first.is_some());
    assert_eq!(
        p.set_status(n, ReviewState::Accepted, "Bob").unwrap(),
        None,
        "unchanged"
    );
    let saved = Saved::of(&mut p);
    let w = written(&saved);
    assert_eq!(w.len(), 1);
    let d = &w[0];
    assert_eq!(d.get(b"Subtype").unwrap().as_name().unwrap(), b"Text");
    assert_eq!(string(d, b"State"), "Accepted");
    assert_eq!(string(d, b"StateModel"), "Review");
    assert_eq!(string(d, b"T"), "Bob");
    assert_eq!(string(d, b"Contents"), "Accepted set by Bob");
    assert_eq!(d.get(b"F").unwrap().as_i64().unwrap(), 30);
    assert!(d.has(b"M") && d.has(b"CreationDate") && d.has(b"IRT"));
    let rect = |d: &Dictionary| d.get(b"Rect").unwrap().clone();
    let comment = (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .find(|d| d.get(b"Subtype").is_ok() && d.has(b"Rect") && !d.has(b"State"))
        .unwrap();
    assert_eq!(rect(d), rect(comment));
    // Read back, then changed again: the earlier status stays as its history.
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let a = back.annotations();
    assert_eq!(a.len(), 1);
    let n = a[0].id;
    assert_eq!(a[0].status[0].state, ReviewState::Accepted);
    assert_eq!(a[0].status[0].by, "Bob");
    assert!(!a[0].status[0].date.is_empty());
    back.set_status(n, ReviewState::Rejected, "Ann").unwrap();
    let states: Vec<ReviewState> = (back.annotation(n).unwrap().status.iter())
        .map(|s| s.state)
        .collect();
    assert_eq!(states, [ReviewState::Rejected, ReviewState::Accepted]);
    // Clearing a status that isn't set does nothing.
    let mut fresh = page();
    let m = (fresh.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Hi", "Sam")).unwrap();
    assert_eq!(fresh.set_status(m, ReviewState::None, "Bob").unwrap(), None);
}

/// Ticking writes a Marked state under its maker's name; ticking again does nothing, and
/// taking it off writes Unmarked.
#[test]
fn ticking_writes_a_marked_state_under_its_makers_name() {
    let mut p = page();
    let n = (p.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Check", "Sam")).unwrap();
    assert!(p.set_ticked(n, true, "Ann").unwrap().is_some());
    assert_eq!(p.set_ticked(n, true, "Ann").unwrap(), None, "unchanged");
    let untick = p.set_ticked(n, false, "Bob").unwrap();
    assert_eq!(untick, None, "Bob hadn't ticked");
    assert_eq!(p.annotation(n).unwrap().ticked_by, ["Ann"]);
    let w = written(&Saved::of(&mut p));
    assert_eq!(w.len(), 1);
    assert_eq!(string(&w[0], b"StateModel"), "Marked");
    assert_eq!(string(&w[0], b"Contents"), "Marked set by Ann");
    assert!(p.set_ticked(n, false, "Ann").unwrap().is_some());
    assert!(p.annotation(n).unwrap().ticked_by.is_empty());
    assert_eq!(p.annotations().len(), 1, "ticks aren't replies");
}

/// Replies take a status as comments do (Acrobat's); what isn't a comment doesn't.
#[test]
fn replies_take_a_status_and_other_annotations_none() {
    let mut p = page();
    let n = (p.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Check", "Sam")).unwrap();
    let r = p.add_reply(n, "Done", "Bob").unwrap();
    p.set_status(r, ReviewState::Completed, "Sam").unwrap();
    let a = p.annotations();
    assert_eq!(a.len(), 2);
    assert!(a[0].status.is_empty());
    assert_eq!(a[1].status[0].state, ReviewState::Completed);
    let link = add(&mut p, "Link", dictionary! {});
    assert!(p.set_status(link, ReviewState::Accepted, "Bob").is_err());
    assert!(p.set_ticked((999, 0), true, "Bob").is_err());
    // Nor does a state reply.
    let rejected = p.set_status(r, ReviewState::Rejected, "Sam").unwrap();
    let on_state = rejected.unwrap();
    let again = p.set_status(on_state, ReviewState::Accepted, "Bob");
    assert!(again.is_err());
}

/// Removing a comment takes its states with it, and choosing what to remove by kind never
/// takes a status off a comment that stays.
#[test]
fn states_go_with_their_comment_alone() {
    let mut p = page();
    let n = (p.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Check", "Sam")).unwrap();
    let line = [[50.0, 50.0, 150.0, 62.0]];
    let h = p.add_markup(0, &AnnotKind::Highlight, &line, [1.0; 3], "");
    let h = h.unwrap();
    p.set_status(n, ReviewState::Accepted, "Bob").unwrap();
    p.set_status(h, ReviewState::Rejected, "Bob").unwrap();
    p.set_ticked(h, true, "Bob").unwrap();
    // The notes are chosen; the highlight's states aren't offered.
    let notes = |a: &limarepdf_core::Annot| a.kind == AnnotKind::Note;
    let gone = p.remove_annotations(None, notes).unwrap();
    assert_eq!(gone, 2, "the note and its state");
    let left = p.annotations();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].status[0].state, ReviewState::Rejected);
    assert_eq!(left[0].ticked_by, ["Bob"]);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Accepted set by Bob"]);
    saved.assert_kept(&["Rejected set by Bob", "Marked set by Bob"]);
    let mut p = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let h = p.annotations()[0].id;
    assert_eq!(p.remove_annotation(h).unwrap(), 3);
    Saved::of(&mut p).assert_gone(&["Rejected set by Bob", "Marked set by Bob"]);
}

/// Several comments removed together (#246), as the app deletes those selected: each with
/// its replies and states, in one pass, counted once each, a reply chosen with its comment
/// too; the comment not chosen kept with its reply. None of what went is left in the saved
/// file, nor anything it held left unreachable there.
#[test]
fn several_comments_go_together_with_their_replies() {
    let mut p = page();
    let yellow = [1.0, 0.8, 0.2];
    let n = (p.add_note(0, (20.0, 20.0), yellow, "Walrus note", "Sam")).unwrap();
    let r = p.add_reply(n, "Walrus reply", "Bob").unwrap();
    let line = [[50.0, 50.0, 150.0, 62.0]];
    let h = p.add_markup(0, &AnnotKind::Highlight, &line, [1.0; 3], "Seal mark");
    let h = h.unwrap();
    p.set_status(h, ReviewState::Rejected, "Bob").unwrap();
    let k = (p.add_note(0, (200.0, 20.0), yellow, "Otter note", "Sam")).unwrap();
    p.add_reply(k, "Otter reply", "Bob").unwrap();
    seeds::pdf(&p);
    let gone = p.remove_annotations_by_id(&[n, h, r]).unwrap();
    assert_eq!(gone, 4, "the note, its reply, the highlight and its state");
    let left: Vec<_> = p.annotations().into_iter().map(|a| a.contents).collect();
    assert_eq!(left, ["Otter note", "Otter reply"]);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Walrus note", "Walrus reply", "Seal mark"]);
    saved.assert_gone(&["Rejected set by Bob"]);
    saved.assert_kept(&["Otter note", "Otter reply"]);
    assert_eq!(saved.unreachable(), []);
    let mut p = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(p.annotations().len(), 2, "read again");
    // Nothing to remove changes nothing.
    assert_eq!(p.remove_annotations_by_id(&[]).unwrap(), 0);
    assert_eq!(p.annotations().len(), 2);
}

/// Flattening draws a comment in and drops its states, as it drops replies.
#[test]
fn flattening_drops_the_states() {
    let mut p = page();
    let n = (p.add_note(0, (20.0, 20.0), [1.0, 0.8, 0.2], "Check", "Sam")).unwrap();
    p.set_status(n, ReviewState::Accepted, "Bob").unwrap();
    p.set_ticked(n, true, "Bob").unwrap();
    assert_eq!(p.flatten_annotations(None).unwrap().drawn, 1);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Accepted set by Bob", "Marked set by Bob"]);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert!(back.annotations().is_empty());
}
