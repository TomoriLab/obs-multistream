//! Admit starts on the controller thread before keychain or network work begins.
use super::{Effect, Session, Target, tr};
use obs_multistream_encoding::Plan;
use obs_multistream_encoding::application::capacity::{AdmissionError, Demand, admit};

impl Session {
    pub(super) fn admit(&self, candidate: &Target, pending: &[Effect]) -> Result<(), &'static str> {
        let Some(limits) = self.profile.config().limits else {
            return Ok(());
        };
        let resolve = |target: &Target| {
            Plan::resolve(
                target,
                &target.encoding,
                &self.media.encoders,
                self.group.epoch(),
            )
            .map_err(|_| tr("plugin.check_available_hw_encoders"))
        };
        let next = resolve(candidate)?;
        let mut reserved = Vec::new();
        for target in &self.profile.config().targets {
            // Broadcast starts have all entered Starting, including requests not yet considered.
            // Count only earlier reservations and keep each running recipe through retry and drain.
            if target.id == candidate.id
                || pending.iter().any(
                    |effect| matches!(effect, Effect::Begin(ticket, _) if ticket.id == target.id),
                )
            {
                continue;
            }
            if let Some(running) = self.group.current(&target.id) {
                reserved.push(resolve(running)?);
            }
        }
        let main_kbps = (next == Plan::Main || reserved.contains(&Plan::Main))
            .then(|| self.media.main.configured_kbps())
            .flatten();
        admit(
            reserved
                .iter()
                .map(|plan| Demand::from_plan(plan, main_kbps)),
            Demand::from_plan(&next, main_kbps),
            limits,
        )
        .map(|_| ())
        .map_err(|err| match err {
            AdmissionError::UnknownMainBitrate => tr("plugin.budget_unknown_main"),
            AdmissionError::VideoSessionsExceeded { .. } => tr("plugin.budget_sessions"),
            AdmissionError::BandwidthExceeded { .. } => tr("plugin.budget_rate"),
        })
    }
}
