use super::*;

impl Vault {
    pub(super) fn write_to_drive(
        &self,
        drive: &Drive,
        scope_tag: &str,
        id: &str,
        sealed: &[u8],
        access: &Access,
    ) -> Result<(), TransportError> {
        let chain = self.keys.chain_tag();
        if !drive.state(chain)? {
            return Err(TransportError::ChainMissing);
        }
        drive
            .write(chain, scope_tag, id, sealed, access)
            .map_err(Into::into)
    }

    fn remove_from_drive(
        &self,
        drive: &Drive,
        scope: &str,
        ids: &[String],
        access: &Access,
    ) -> Result<(), TransportError> {
        let chain = self.keys.chain_tag();
        let scope = self.keys.scope_tag(scope);
        let covered: HashSet<_> = ids.iter().map(String::as_str).collect();
        for (id, copies) in drive.scope(chain, &scope)? {
            if covered.contains(id.as_str()) {
                for row in copies {
                    access.change(|| drive.delete(&row))?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn write_while(
        &self,
        access: &Access,
        scope: &str,
        payload: &str,
    ) -> Result<String, TransportError> {
        let id = state::sync_engine::sync_core::new_file_id()
            .map_err(|e| TransportError::Failed(e.code().to_owned()))?;
        let restored = restore_legacy_passwords(payload.as_bytes(), &self.keys)
            .map_err(TransportError::Failed)?;
        self.write_under(access, scope, &restored, &id)?;
        Ok(id)
    }

    pub(crate) fn remove_while(
        &self,
        access: &Access,
        scope: &str,
        ids: &[String],
    ) -> Result<(), TransportError> {
        if let Some(drive) = &self.drive {
            return self.remove_from_drive(drive, scope, ids, access);
        }
        self.remove_local_files(&self.keys.scope_tag(scope), ids, access)
    }
}
