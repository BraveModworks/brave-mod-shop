//! Offline author fixture: evaluate actual package bytes against synthetic
//! native observations using the real broker reconciliation path.
use bms_broker::{
    Broker, Capability, NativeObservation, NativeReconcileOutcome, NativeRowModel, NativeRowPlan,
    NativeRowTarget, NativeTargetError, WindowKey,
};
use bms_sdk::{rows::RowModel, verify_file};
use serde_json::json;
use std::{
    io::{self, Read},
    path::Path,
};

struct Target {
    observation: NativeObservation,
    rows: Option<Vec<u8>>,
}

impl NativeRowTarget for Target {
    fn observe(&mut self, window: WindowKey) -> Result<NativeObservation, NativeTargetError> {
        if self.observation.model.window != window {
            return Err(NativeTargetError::Unavailable);
        }
        Ok(self.observation.clone())
    }

    fn commit_rows(
        &mut self,
        expected: &NativeObservation,
        plan: &NativeRowPlan,
    ) -> Result<(), NativeTargetError> {
        if expected != &self.observation
            || plan.window != expected.model.window
            || plan.generation != expected.generation
            || plan.placements.len() != expected.model.item_keys.len()
            || plan
                .placements
                .iter()
                .zip(&expected.model.item_keys)
                .any(|((key, _), expected)| key != expected)
        {
            return Err(NativeTargetError::Stale);
        }
        self.rows = Some(
            plan.placements
                .iter()
                .map(|(_, placement)| placement.row)
                .collect(),
        );
        Ok(())
    }

    fn restore_stock(&mut self, window: WindowKey) -> Result<(), NativeTargetError> {
        if self.observation.model.window != window {
            return Err(NativeTargetError::Unavailable);
        }
        self.rows = None;
        Ok(())
    }
}

fn observation(window: WindowKey, generation: u64, model: RowModel) -> NativeObservation {
    let item_keys = (1..=model.items.len() as u64).collect();
    NativeObservation {
        generation,
        model: NativeRowModel {
            window,
            model,
            item_keys,
        },
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [bundle] = args.as_slice() else {
        return Err("usage: declared_row_fixture <unsigned bundle>; models on stdin".into());
    };
    let package = verify_file(Path::new(bundle))?;
    if package.row_policy().is_none() {
        return Err("package does not declare a row policy".into());
    }
    let mut bytes = Vec::new();
    io::stdin().take(32769).read_to_end(&mut bytes)?;
    if bytes.len() > 32768 {
        return Err("fixture exceeds 32 KiB".into());
    }
    let models: Vec<RowModel> = serde_json::from_slice(&bytes)?;
    if !(1..=16).contains(&models.len()) || models.iter().any(|m| !m.valid()) {
        return Err("invalid or excessive fixture observations".into());
    }

    let broker_error = |e| io::Error::other(format!("broker: {e:?}"));
    let mut broker = Broker::new(0);
    let window = broker.add_window(false).map_err(broker_error)?;
    let (session, _) = broker
        .open_session(
            package,
            window,
            &[Capability::LayoutTabs, Capability::LayoutRows],
            0,
        )
        .map_err(broker_error)?;
    let mut results = Vec::new();
    let mut target = Target {
        observation: observation(window, 1, models[0].clone()),
        rows: None,
    };
    for (index, model) in models.into_iter().enumerate() {
        target.observation = observation(window, index as u64 + 1, model);
        let outcome = broker
            .reconcile_declared_row_target(session, &mut target)
            .map_err(broker_error)?;
        if matches!(
            outcome,
            NativeReconcileOutcome::Revoked | NativeReconcileOutcome::RecoveryRequired
        ) {
            return Err("fixture target retired".into());
        }
        results.push(json!({"rows":target.rows,"outcome":format!("{outcome:?}")}));
    }
    broker.revoke(session).map_err(broker_error)?;
    let restored = broker
        .reconcile_native_target(window, &mut target)
        .map_err(broker_error)?
        == NativeReconcileOutcome::Stock
        && target.rows.is_none();
    if !restored {
        return Err("fixture did not restore stock".into());
    }
    println!("{}", json!({"results":results,"restored":restored}));
    Ok(())
}
