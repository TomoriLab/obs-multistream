#![allow(clippy::expect_used)]
use obs_multistream_destinations::{Config, Control, Target};
use obs_multistream_streaming::{Effect, Failure, Group, Report, State, Ticket};
use std::time::Duration;

const T: Duration = Duration::ZERO;

fn configuration() -> Config {
    let mut config = Config::default();
    for (id, linked) in [("a", true), ("b", false)] {
        config.targets.push(Target {
            id: id.into(),
            name: id.into(),
            control: if linked {
                Control::Linked
            } else {
                Control::Independent
            },
            auto_start: linked,
            endpoint: "rtmps://localhost/live".into(),
            ..Target::default()
        });
    }
    config
}

fn begin(effects: Vec<Effect>) -> Ticket {
    assert_eq!(effects.len(), 1);
    match effects.into_iter().next() {
        Some(Effect::Begin(ticket, _)) => ticket,
        effects => unreachable!("unexpected effect {effects:?}"),
    }
}

#[test]
fn one_independent_stream_outlives_multiple_linked_sessions() {
    let mut group = Group::new(2, configuration()).expect("config");
    assert!(group.start("a", T).is_empty());
    let independent = begin(group.start("b", T));
    group.report(&independent, Report::Started, T);
    assert!(group.main_started(true, T).is_empty());
    assert!(group.start("a", T).is_empty());
    assert!(group.main_stopped(T).is_empty());
    let linked = begin(group.main_started(false, T));
    group.report(&linked, Report::Started, T);
    assert_eq!(group.stop("a", T), vec![Effect::Stop(linked.clone())]);
    group.report(&linked, Report::Drained, T);
    assert!(group.main_started(false, T).is_empty());
    assert!(group.main_stopped(T).is_empty());
    let fresh = begin(group.main_started(false, T));
    assert_ne!(linked, fresh);
    assert_eq!(group.main_stopped(T), vec![Effect::Stop(fresh)]);
    assert_eq!(group.state("b"), Some(State::Live));
    assert_eq!(group.ticket("b"), Some(&independent));
}

#[test]
fn global_stop_cancels_queued_restart_and_late_callbacks_are_fenced() {
    let mut group = Group::new(4, configuration()).expect("config");
    let first = begin(group.start("b", T));
    group.stop("b", T);
    group.start("b", T);
    let serial = group.serial();
    group.stop_all(T);
    assert_ne!(serial, group.serial());
    assert!(group.start("b", T).is_empty());
    assert_eq!(
        group.report(&first, Report::Started, T),
        vec![Effect::Stop(first.clone())]
    );
    assert!(group.report(&first, Report::Drained, T).is_empty());
    assert_eq!(group.state("b"), Some(State::Idle));
    let next = begin(group.start("b", T));
    assert!(group.report(&first, Report::Started, T).is_empty());
    assert_ne!(first, next);
    let mut other = Group::new(5, configuration()).expect("config");
    let other_ticket = begin(other.start("b", T));
    assert!(other.report(&first, Report::Started, T).is_empty());
    assert_eq!(other.state("b"), Some(State::Starting));
    assert_ne!(other_ticket, first);
}

#[test]
fn a_retry_keeps_its_frozen_recipe_and_manual_restart_uses_the_new_one() {
    let mut group = Group::new(1, configuration()).expect("config");
    let first = begin(group.start("b", T));
    group.report(&first, Report::Started, T);
    let mut edited = configuration();
    edited.targets.last_mut().expect("b").encoding.track = 5;
    assert!(group.accepts(&edited));
    group.update(edited).expect("edit");
    assert!(group.pending("b"));
    let mut bad = configuration();
    bad.targets.last_mut().expect("b").endpoint = "rtmps://other.invalid/live".into();
    assert!(!group.accepts(&bad));
    assert_eq!(
        group.report(&first, Report::Ended(Failure::Disconnected), T),
        vec![Effect::Drain(first.clone())]
    );
    group.report(&first, Report::Drained, T);
    let time = Duration::from_secs(2);
    let retry = group.tick(time);
    assert!(matches!(retry.first(),Some(Effect::Begin(_,t)) if t.encoding.track==1));
    let second = begin(retry);
    group.stop("b", time);
    group.report(&second, Report::Drained, time);
    let restart = group.start("b", time);
    assert!(matches!(restart.first(),Some(Effect::Begin(_,t)) if t.encoding.track==5));
    assert!(!group.pending("b"));
}

#[test]
fn stopping_during_backoff_never_reopens_a_connection() {
    let mut group = Group::new(2, configuration()).expect("config");
    let first = begin(group.main_started(false, T));
    group.report(&first, Report::Ended(Failure::Disconnected), T);
    group.report(&first, Report::Drained, T);
    group.main_stopped(T);
    assert!(group.tick(Duration::from_secs(200)).is_empty());
    assert_eq!(group.state("a"), Some(State::Idle));
}

#[test]
fn failure_before_activation_still_releases_and_allows_an_explicit_retry() {
    let mut group = Group::new(3, configuration()).expect("config");
    let first = begin(group.start("b", T));
    group.report(&first, Report::Ended(Failure::Encoder), T);
    group.report(&first, Report::Drained, T);
    assert_eq!(group.state("b"), Some(State::Failed(Failure::Encoder)));
    let next = begin(group.start("b", T));
    assert_ne!(first, next);
    assert!(group.report(&first, Report::Drained, T).is_empty());
    assert_eq!(group.state("b"), Some(State::Starting));
}

#[test]
fn pending_edits_do_not_change_the_encoder_in_use() {
    use obs_multistream_destinations::Encoder;
    let mut c = configuration();
    c.targets.first_mut().expect("a").encoding.encoder = Encoder::Main;
    let mut g = Group::new(8, c.clone()).expect("config");
    let t = begin(g.main_started(false, T));
    g.report(&t, Report::Started, T);
    c.targets.first_mut().expect("a").encoding.encoder = Encoder::Nvenc;
    g.update(c).expect("edit");
    assert!(g.pending("a"));
    assert!(
        g.current("a")
            .is_some_and(|t| t.encoding.encoder == Encoder::Main)
    );
}
