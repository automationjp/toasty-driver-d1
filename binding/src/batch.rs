use super::*;

/// SQL is supplied by the application. Never interpolate user input into it.
pub struct Write<'a> {
    pub sql: &'a str,
    pub params: Vec<stmt::Value>,
}

impl D1 {
    /// A single D1 batch. No splitting, automatic retries or sequential fallback.
    pub async fn batch(&self, writes: &[Write<'_>]) -> Result<Vec<usize>> {
        if writes.is_empty() {
            return Ok(Vec::new());
        }
        let statements = writes
            .iter()
            .map(|w| prepare(&self.0, w.sql, &w.params))
            .collect::<Result<Vec<_>>>()?;
        let results = self.0.batch(statements).await.map_err(failure)?;
        if results.len() != writes.len() {
            return Err(failure("missing D1 batch result"));
        }
        results.iter().map(changes).collect()
    }
}

pub(super) fn changes(result: &worker::D1Result) -> Result<usize> {
    if !result.success() {
        return Err(failure(result.error().unwrap_or_default()));
    }
    result
        .meta()
        .map_err(failure)?
        .and_then(|m| m.changes)
        .ok_or_else(|| failure("missing D1 changes"))
}
