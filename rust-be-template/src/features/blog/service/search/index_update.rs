use uuid::Uuid;

use super::search_index::PostSearchIndex;

impl PostSearchIndex {
    pub(crate) fn begin_rebuild(&self) -> anyhow::Result<()> {
        let writer = self
            .inner
            .writer
            .write()
            .map_err(|e| anyhow::anyhow!("Writer lock poisoned: {e}"))?;
        writer.delete_all_documents()?;
        Ok(())
    }

    pub(crate) fn finish_rebuild(&self) -> anyhow::Result<()> {
        self.commit()
    }

    pub(crate) fn abort_rebuild(&self) -> anyhow::Result<()> {
        let mut writer = self
            .inner
            .writer
            .write()
            .map_err(|e| anyhow::anyhow!("Writer lock poisoned: {e}"))?;
        writer.rollback()?;
        Ok(())
    }

    pub fn update_post(&self, post_id: Uuid, title: &str, tags: &[String]) -> anyhow::Result<()> {
        self.remove_post(post_id)?;
        self.index_post(post_id, title, tags)?;
        self.commit()
    }

    pub fn remove_post_and_commit(&self, post_id: Uuid) -> anyhow::Result<()> {
        self.remove_post(post_id)?;
        self.commit()
    }
}
