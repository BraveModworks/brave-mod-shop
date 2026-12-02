//! Shared authority for manual and host-evaluated row intents.
use super::{BrokerResult, ErrorCode, Layout, SessionKey, Window, STOCK_LAYOUT};
use bms_sdk::row_layout::{plan_rows, RowIntent, RowItem};

impl Window {
    pub(super) fn check_row_owner(&self, key: SessionKey) -> BrokerResult<()> {
        if self.owner.is_some() && self.owner != Some(key) {
            return Err(ErrorCode::Conflict);
        }
        Ok(())
    }

    fn check_row_revision(&self, key: SessionKey, revision: u64) -> BrokerResult<()> {
        if self.revision != revision {
            return Err(ErrorCode::StaleState);
        }
        self.check_row_owner(key)
    }

    pub(super) fn claim_rows(
        &mut self,
        key: SessionKey,
        revision: u64,
        rows: Vec<u8>,
    ) -> BrokerResult<bool> {
        self.check_row_revision(key, revision)?;
        let model = self.row_model.as_ref().ok_or(ErrorCode::UnsupportedBuild)?;
        let row_count = model
            .assignment_rows(&rows)
            .ok_or(ErrorCode::InvalidArgument)?;
        let intent = RowIntent {
            width_px: model.width_px,
            height_px: model.height_px,
            gap_px: model.gap_px,
            row_gap_px: model.row_gap_px,
            row_count,
            items: model
                .items
                .iter()
                .zip(rows)
                .enumerate()
                .map(|(i, (item, row))| RowItem {
                    id: i as u32 + 1,
                    row,
                    preferred_width_px: item.0,
                    min_width_px: item.1,
                })
                .collect(),
        };
        let plan = plan_rows(&intent).map_err(|_| ErrorCode::InvalidArgument)?;
        let changed = self.owner != Some(key) || self.row_plan.as_ref() != Some(&plan);
        if changed {
            self.revision = self.revision.checked_add(1).ok_or(ErrorCode::Internal)?;
            self.owner = Some(key);
            self.layout = Layout {
                tab_height_px: model.height_px,
                tab_gap_px: u16::from(model.gap_px),
            };
            self.row_plan = Some(plan);
        }
        Ok(changed)
    }

    pub(super) fn release_rows(&mut self, key: SessionKey, revision: u64) -> BrokerResult<bool> {
        self.check_row_revision(key, revision)?;
        if self.owner == Some(key) && self.row_plan.is_none() {
            return Err(ErrorCode::InvalidArgument);
        }
        let changed = self.row_plan.is_some();
        if changed {
            self.revision = self.revision.checked_add(1).ok_or(ErrorCode::Internal)?;
            self.owner = None;
            self.layout = STOCK_LAYOUT;
            self.row_plan = None;
        }
        Ok(changed)
    }
}
