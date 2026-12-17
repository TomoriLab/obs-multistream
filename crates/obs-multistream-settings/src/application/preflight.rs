//! Estimate a checked batch in the same order and with the same resource keys as the host.
use super::{
    editor::{Editor, StartPlan},
    workflow::Forecast,
};
use obs_multistream_destinations::wire::Row;
use obs_multistream_encoding::{
    Plan, Totals,
    application::capacity::{AdmissionError, Demand, admit},
    totals,
};
use obs_multistream_i18n::tr;

impl Editor {
    fn running_plan(&self, row: &Row) -> Option<Plan> {
        let config = &self.snapshot.config;
        let target = config.targets.iter().find(|target| target.id == row.id)?;
        let settings = if row.pending {
            row.running_encoding.clone()?
        } else {
            config.effective(target).ok()?
        };
        Plan::resolve(
            target,
            &settings,
            &self.snapshot.encoders,
            self.snapshot.epoch,
        )
        .ok()
    }

    /// Return the sum of known media rates, keeping any unknown entries visible to the operator.
    fn estimate(&self, plans: &[Plan]) -> Totals {
        let mut total = totals(plans.iter().filter_map(|plan| match plan {
            Plan::Pool(route) => Some(route),
            Plan::Main => None,
        }));
        if let Some(rate) = self.snapshot.main_kbps {
            for _ in plans.iter().filter(|plan| matches!(plan, Plan::Main)) {
                total.kbps = total.kbps.saturating_add(rate);
            }
        }
        total
    }

    fn preflight(&self) -> (StartPlan, Forecast) {
        let mut eligible = Vec::new();
        let mut excluded = Vec::new();
        let mut reserved = Vec::new();
        let mut unknown = 0;
        let main = self.snapshot.main_kbps;
        for row in &self.snapshot.rows {
            if matches!(
                row.state.as_str(),
                "starting" | "live" | "stopping" | "retry"
            ) {
                if let Some(plan) = self.running_plan(row) {
                    reserved.push(plan);
                } else {
                    unknown += 1;
                }
            }
        }
        let current = self.estimate(&reserved);
        for id in &self.checked {
            let candidate = self.check_start_eligibility(id).and_then(|next| {
                if let Some(limits) = self.snapshot.config.limits {
                    if unknown != 0 {
                        return Err(tr("settings.limits.unknown"));
                    }
                    admit(
                        reserved.iter().map(|plan| Demand::from_plan(plan, main)),
                        Demand::from_plan(&next, main),
                        limits,
                    )
                    .map_err(|error| match error {
                        AdmissionError::UnknownMainBitrate => tr("settings.limits.unknown"),
                        AdmissionError::BandwidthExceeded { .. } => tr("settings.limits.bandwidth"),
                        AdmissionError::VideoSessionsExceeded { .. } => {
                            tr("settings.limits.hardware")
                        }
                    })?;
                }
                Ok(next)
            });
            match candidate {
                Ok(plan) => {
                    eligible.push(id.clone());
                    reserved.push(plan);
                }
                Err(reason) => excluded.push((id.clone(), reason.to_owned())),
            }
        }
        if main.is_none() {
            unknown += reserved
                .iter()
                .filter(|plan| matches!(plan, Plan::Main))
                .count();
        }
        let combined = self.estimate(&reserved);
        (
            StartPlan { eligible, excluded },
            Forecast {
                current,
                combined,
                unknown,
            },
        )
    }

    #[must_use]
    pub fn plan(&self) -> StartPlan {
        self.preflight().0
    }

    #[must_use]
    pub fn forecast(&self) -> Forecast {
        self.preflight().1
    }
}
