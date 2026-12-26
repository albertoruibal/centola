use super::*;

pub(super) type JobHandle = RunHandle<StoredReviewSession>;

impl JobHandle {
    pub(super) fn batch_plan(&self) -> (usize, usize) {
        self.with_record(|record| {
            (
                record.job.batch_index.saturating_sub(1) as usize,
                record.batches.len(),
            )
        })
    }

    pub(super) fn max_comments(&self) -> usize {
        self.with_record(|record| record.rule.max_comments as usize)
    }

    pub(super) fn comments_len(&self) -> usize {
        self.with_record(|record| record.job.comments.len())
    }
}
