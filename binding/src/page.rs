use super::*;

/// Each row starts with the cursor key, followed by the requested columns.
#[derive(Debug)]
pub struct Page {
    pub rows: Vec<Vec<Json>>,
    pub next: Option<i64>,
}

fn name(s: &str) -> Result<String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(failure("expected a simple SQL identifier"));
    }
    Ok(format!("\"{s}\""))
}

fn query(
    scope: Option<(&str, &str)>,
    table: &str,
    key: &str,
    columns: &[&str],
    after: Option<i64>,
    size: usize,
) -> Result<(String, Vec<stmt::Value>)> {
    if !(1..=1000).contains(&size) {
        return Err(failure("page size must be 1..=1000"));
    }
    let key = format!("t.{}", name(key)?);
    let mut projection = key.clone();
    for col in columns {
        projection.push_str(&format!(", t.{}", name(col)?))
    }
    let mut params = Vec::new();
    let mut filter = String::new();
    if let Some((column, value)) = scope {
        filter = format!(" WHERE t.{} = ?", name(column)?);
        params.push(stmt::Value::String(value.to_owned()));
    }
    if let Some(n) = after {
        let value = stmt::Value::I64(n);
        value::param_to_json(&value).map_err(failure)?;
        params.push(value);
        filter.push_str(if scope.is_some() { " AND " } else { " WHERE " });
        filter.push_str(&format!("{key} > ?"));
    }
    params.push(stmt::Value::I64((size + 1) as i64));
    Ok((
        format!(
            "SELECT {projection} FROM {} AS t{filter} ORDER BY {key} ASC LIMIT ?",
            name(table)?
        ),
        params,
    ))
}

fn page(mut rows: Vec<Vec<Json>>, after: Option<i64>, size: usize) -> Result<Page> {
    let mut last = after;
    let more = rows.len() > size;
    let mut next = None;
    for (i, row) in rows.iter().enumerate() {
        let key = row
            .first()
            .and_then(Json::as_i64)
            .ok_or_else(|| failure("expected an integer cursor"))?;
        if last.is_some_and(|prev| key <= prev) || key.unsigned_abs() > 9_007_199_254_740_991 {
            return Err(failure("cursor must be safe and strictly increasing"));
        }
        last = Some(key);
        if more && i + 1 == size {
            next = last
        }
    }
    rows.truncate(size);
    Ok(Page { rows, next })
}

impl D1 {
    /// Requires a UNIQUE NOT NULL immutable integer key. No cross-page snapshot.
    pub async fn page(
        &self,
        table: &str,
        key: &str,
        columns: &[&str],
        after: Option<i64>,
        size: usize,
    ) -> Result<Page> {
        self.page_with_scope(table, key, columns, after, size, None)
            .await
    }

    /// Optionally restrict all pages to one string-valued partition.
    /// Obtain the partition from the authenticated application context.
    pub async fn page_with_scope(
        &self,
        table: &str,
        key: &str,
        columns: &[&str],
        after: Option<i64>,
        size: usize,
        scope: Option<(&str, &str)>,
    ) -> Result<Page> {
        let (sql, params) = query(scope, table, key, columns, after, size)?;
        let rows = prepare(&self.0, &sql, &params)?
            .raw::<Json>()
            .await
            .map_err(failure)?;
        page(rows, after, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_is_bound_before_cursor() {
        let (sql, params) = query(
            Some(("recipe", "x' OR 1=1 --")),
            "inputs",
            "id",
            &[],
            Some(4),
            10,
        )
        .unwrap();
        assert!(!sql.contains("OR 1=1"));
        assert!(sql.contains(r#"WHERE t."recipe" = ? AND t."id" > ?"#));
        assert_eq!(params[1], stmt::Value::I64(4));
        assert_eq!(params.len(), 3);
    }
    #[test]
    fn boundaries() {
        let rows = |ids: &[i64]| ids.iter().map(|v| vec![Json::from(*v)]).collect();
        assert_eq!(page(rows(&[]), None, 2).unwrap().next, None);
        assert_eq!(page(rows(&[1, 3]), None, 2).unwrap().next, None);
        let p = page(rows(&[-1, 0, 5]), None, 2).unwrap();
        assert_eq!((p.rows.len(), p.next), (2, Some(0)));
        assert!(page(rows(&[1, 1]), None, 1).is_err());
        assert!(page(rows(&[2]), Some(2), 1).is_err());
        assert!(page(rows(&[i64::MAX]), None, 1).is_err());
    }
    #[test]
    fn bound_cursor() {
        let (sql, params) = query(None, "order", "id", &["select"], Some(42), 2).unwrap();
        assert_eq!(
            sql,
            "SELECT t.\"id\", t.\"select\" FROM \"order\" AS t WHERE t.\"id\" > ? ORDER BY t.\"id\" ASC LIMIT ?"
        );
        assert_eq!(params, vec![stmt::Value::I64(42), stmt::Value::I64(3)]);
        assert!(query(None, "a; DROP", "k", &[], None, 2).is_err());
        assert!(query(None, "a", "k", &[], None, 0).is_err());
        assert!(query(None, "a", "k", &[], None, 1001).is_err());
    }
}
