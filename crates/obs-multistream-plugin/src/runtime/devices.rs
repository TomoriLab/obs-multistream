//! Only the current session may consume a discovery result or a delayed start.
use super::*;

impl Session {
    pub(super) fn refresh_devices(&mut self) -> Outcome {
        self.dirty = true;
        if self.probe.request(&self.media.encoders).is_err() {
            self.media.inventory = Default::default();
            return Err(tr("plugin.device_scan_failed"));
        }
        Ok("")
    }

    pub(super) fn poll_devices(&mut self, now: Duration, worker: &Worker) {
        let Some(inventory) = self.probe.complete() else {
            return;
        };
        self.media.inventory = inventory;
        self.dirty = true;
        for (ticket, target) in std::mem::take(&mut self.probing_starts) {
            if self.group.ticket(&ticket.id) != Some(&ticket)
                || self.group.state(&ticket.id) != Some(State::Starting)
            {
                continue;
            }
            let backend = target.encoding.encoder;
            if target
                .encoding
                .device
                .as_deref()
                .and_then(|id| self.media.inventory.select(backend, id))
                .is_none()
            {
                self.fail(
                    &ticket,
                    Failure::Encoder,
                    tr("plugin.device_unavailable"),
                    now,
                    worker,
                );
            } else {
                self.authorize(ticket, target, now, worker);
            }
        }
    }
}
