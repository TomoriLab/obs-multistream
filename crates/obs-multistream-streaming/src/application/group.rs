//! The group owns session boundaries; individual controllers never call OBS.
use crate::{Action, Controller, Event, Failure, RetryPolicy, State};
use obs_multistream_destinations::{Config, Control, Target};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ticket {
    pub id: String,
    epoch: u64,
    nonce: u64,
    attempt: u64,
}

impl Ticket {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn nonce(&self) -> u64 {
        self.nonce
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    Started,
    Ended(Failure),
    Drained,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Begin(Ticket, Box<Target>),
    Stop(Ticket),
    Drain(Ticket),
}

struct Lane {
    next: Target,
    current: Option<Target>,
    ticket: Option<Ticket>,
    ctl: Controller,
}

impl Lane {
    fn busy(&self) -> bool {
        !matches!(self.ctl.state(), State::Idle | State::Failed(_))
    }
    fn change(&mut self, target: Target) -> bool {
        if self.busy()
            && (self.next.binding() != target.binding() || self.next.control != target.control)
        {
            return false;
        }
        self.next = target;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conflict;

pub struct Group {
    lanes: BTreeMap<String, Lane>,
    epoch: u64,
    serial: u64,
    next_nonce: u64,
    main_live: bool,
    delayed: bool,
    stopping: bool,
}

impl Group {
    pub fn new(epoch: u64, config: Config) -> Result<Self, Conflict> {
        let mut group = Self {
            lanes: BTreeMap::new(),
            epoch,
            serial: 1,
            next_nonce: 0,
            main_live: false,
            delayed: false,
            stopping: false,
        };
        group.update(config)?;
        Ok(group)
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn serial(&self) -> u64 {
        self.serial
    }
    pub fn main_live(&self) -> bool {
        self.main_live
    }
    pub fn delayed(&self) -> bool {
        self.delayed
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }

    pub fn accepts(&self, config: &Config) -> bool {
        !self.stopping
            && config.validate().is_ok()
            && self.lanes.values().filter(|l| l.busy()).all(|lane| {
                config.targets.iter().any(|updated| {
                    updated.id == lane.next.id
                        && updated.control == lane.next.control
                        && updated.binding() == lane.next.binding()
                })
            })
    }

    pub fn update(&mut self, config: Config) -> Result<(), Conflict> {
        if !self.accepts(&config) {
            return Err(Conflict);
        }
        let mut lanes = BTreeMap::new();
        for item in &config.targets {
            let mut target = item.clone();
            target.encoding = config.effective(item).map_err(|_| Conflict)?;
            let lane = if let Some(mut lane) = self.lanes.remove(&target.id) {
                if !lane.change(target) {
                    return Err(Conflict);
                }
                lane
            } else {
                Lane {
                    ctl: Controller::new(
                        RetryPolicy::new(target.retry_limit).map_err(|_| Conflict)?,
                    ),
                    next: target,
                    current: None,
                    ticket: None,
                }
            };
            lanes.insert(item.id.clone(), lane);
        }
        self.lanes = lanes;
        Ok(())
    }

    /// The running recipe stays immutable while the next-start draft is edited.
    pub fn current(&self, id: &str) -> Option<&Target> {
        self.lanes.get(id)?.current.as_ref()
    }
    pub fn ticket(&self, id: &str) -> Option<&Ticket> {
        self.lanes.get(id)?.ticket.as_ref()
    }
    pub fn state(&self, id: &str) -> Option<State> {
        Some(self.lanes.get(id)?.ctl.state())
    }
    pub fn attempts_used(&self, id: &str) -> Option<u8> {
        Some(self.lanes.get(id)?.ctl.attempts_used())
    }
    pub fn busy(&self, id: &str) -> bool {
        self.lanes.get(id).is_some_and(Lane::busy)
    }
    pub fn pending(&self, id: &str) -> bool {
        self.lanes.get(id).is_some_and(|lane| {
            lane.current.as_ref().is_some_and(|active| {
                active.encoding != lane.next.encoding || active.retry_limit != lane.next.retry_limit
            })
        })
    }
    fn allowed(&self, lane: &Lane) -> bool {
        !self.stopping
            && (lane.next.control == Control::Independent || (self.main_live && !self.delayed))
    }
    pub fn start(&mut self, id: &str, now: Duration) -> Vec<Effect> {
        if !self.lanes.get(id).is_some_and(|lane| self.allowed(lane)) {
            return vec![];
        }
        self.event(id, Event::Start, now)
    }

    pub fn stop(&mut self, id: &str, now: Duration) -> Vec<Effect> {
        self.serial = self.serial.saturating_add(1);
        self.event(id, Event::Stop, now)
    }

    pub fn stop_all(&mut self, now: Duration) -> Vec<Effect> {
        self.serial = self.serial.saturating_add(1);
        self.stopping = true;
        let events = self.broadcast(|_| true, Event::Stop, now);
        self.stopping = self.lanes.values().any(Lane::busy);
        events
    }

    pub fn main_started(&mut self, delayed: bool, now: Duration) -> Vec<Effect> {
        let fresh = !self.main_live;
        self.main_live = true;
        self.delayed = delayed;
        if delayed {
            self.serial = self.serial.saturating_add(1);
            return self.broadcast(
                |lane| lane.next.control == Control::Linked,
                Event::Stop,
                now,
            );
        }
        // Reconnects within the same broadcast must respect an earlier manual stop.
        if !fresh || self.stopping {
            return vec![];
        }
        self.broadcast(
            |lane| lane.next.control == Control::Linked && lane.next.auto_start,
            Event::Start,
            now,
        )
    }

    pub fn main_stopped(&mut self, now: Duration) -> Vec<Effect> {
        self.main_live = false;
        self.delayed = false;
        self.serial = self.serial.saturating_add(1);
        self.broadcast(
            |lane| lane.next.control == Control::Linked,
            Event::Stop,
            now,
        )
    }

    pub fn tick(&mut self, now: Duration) -> Vec<Effect> {
        self.broadcast(
            |lane| {
                matches!(lane.ctl.state(),State::RetryWait{due} if now>=due)
                    || (lane.ctl.state() == State::Live && lane.ctl.attempts_used() != 0)
            },
            Event::Tick,
            now,
        )
    }

    pub fn report(&mut self, ticket: &Ticket, report: Report, now: Duration) -> Vec<Effect> {
        if self.ticket(&ticket.id) != Some(ticket) {
            return vec![];
        }
        let event = match report {
            Report::Started => Event::Started(ticket.attempt),
            Report::Ended(failure) => Event::Ended(ticket.attempt, failure),
            Report::Drained => Event::Drained(ticket.attempt),
        };
        let effects = self.event(&ticket.id, event, now);
        if self.stopping && !self.lanes.values().any(Lane::busy) {
            self.stopping = false
        }
        effects
    }

    fn broadcast(
        &mut self,
        filter: impl Fn(&Lane) -> bool,
        event: Event,
        now: Duration,
    ) -> Vec<Effect> {
        let ids: Vec<_> = self
            .lanes
            .iter()
            .filter(|(_, lane)| filter(lane))
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter()
            .flat_map(|id| self.event(&id, event, now))
            .collect()
    }

    fn event(&mut self, id: &str, event: Event, now: Duration) -> Vec<Effect> {
        let Some(lane) = self.lanes.get_mut(id) else {
            return vec![];
        };
        if event == Event::Start && !lane.busy() {
            let Ok(policy) = RetryPolicy::new(lane.next.retry_limit) else {
                return vec![];
            };
            lane.ctl = Controller::new(policy);
        }
        let effect = lane.ctl.on(event, now);
        if matches!(event, Event::Drained(_))
            && !matches!(lane.ctl.state(), State::Live | State::Starting)
        {
            lane.ticket = None;
        }
        if !lane.busy() {
            lane.current = None
        }
        match effect {
            Some(Action::Begin(attempt)) => {
                let Some(nonce) = self.next_nonce.checked_add(1) else {
                    return vec![];
                };
                self.next_nonce = nonce;
                let ticket = Ticket {
                    id: id.to_owned(),
                    epoch: self.epoch,
                    nonce,
                    attempt,
                };
                lane.ticket = Some(ticket.clone());
                // A retry must not pick up pending edits on an unrelated reconnect.
                if lane.ctl.attempts_used() == 0 {
                    lane.current = Some(lane.next.clone());
                }
                let recipe = lane.current.as_ref().unwrap_or(&lane.next);
                vec![Effect::Begin(ticket, Box::new(recipe.clone()))]
            }
            Some(Action::Stop(_)) => lane.ticket.clone().map(Effect::Stop).into_iter().collect(),
            Some(Action::Drain(_)) => lane.ticket.clone().map(Effect::Drain).into_iter().collect(),
            None => vec![],
        }
    }
}
