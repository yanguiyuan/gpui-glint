use crate::storage::{Field, FieldLink};
use uuid::Uuid;

pub fn field_label(field: &Field) -> String {
    format!("{}.{}", field.table, field.column)
}

pub fn link_matches_scope(link: &FieldLink, connection: Uuid, database: Option<&str>) -> bool {
    link.connection == connection && link.database.as_deref() == database
}

pub fn links_in_scope(
    links: &[FieldLink],
    connection: Uuid,
    database: Option<&str>,
) -> Vec<FieldLink> {
    links
        .iter()
        .filter(|link| link_matches_scope(link, connection, database))
        .cloned()
        .collect()
}

pub fn linked_columns_for_table(
    links: &[FieldLink],
    connection: Uuid,
    database: Option<&str>,
    table: &str,
) -> Vec<String> {
    let mut columns = Vec::new();
    for link in links
        .iter()
        .filter(|link| link_matches_scope(link, connection, database))
    {
        for field in [&link.left, &link.right] {
            if field.table == table && !columns.contains(&field.column) {
                columns.push(field.column.clone());
            }
        }
    }
    columns
}

pub fn linked_columns_in_scoped_links(links: &[FieldLink], table: &str) -> Vec<String> {
    let mut columns = Vec::new();
    for link in links {
        for field in [&link.left, &link.right] {
            if field.table == table && !columns.contains(&field.column) {
                columns.push(field.column.clone());
            }
        }
    }
    columns
}

pub fn linked_targets(
    links: &[FieldLink],
    connection: Uuid,
    database: Option<&str>,
    table: &str,
    column: &str,
) -> Vec<Field> {
    links
        .iter()
        .filter(|link| link_matches_scope(link, connection, database))
        .flat_map(|link| [(&link.left, &link.right), (&link.right, &link.left)])
        .filter(|(from, _)| from.table == table && from.column == column)
        .map(|(_, to)| to.clone())
        .collect()
}

pub fn linked_targets_in_scoped_links(
    links: &[FieldLink],
    table: &str,
    column: &str,
) -> Vec<Field> {
    links
        .iter()
        .flat_map(|link| [(&link.left, &link.right), (&link.right, &link.left)])
        .filter(|(from, _)| from.table == table && from.column == column)
        .map(|(_, to)| to.clone())
        .collect()
}

pub fn toggle_link(
    links: &mut Vec<FieldLink>,
    connection: Uuid,
    database: Option<String>,
    from: Field,
    to: Field,
) -> Result<bool, String> {
    if from == to {
        return Err("不能将字段与自身建立关联".to_owned());
    }
    let before = links.len();
    links.retain(|link| {
        !(link_matches_scope(link, connection, database.as_deref())
            && ((link.left == from && link.right == to)
                || (link.right == from && link.left == to)))
    });
    if links.len() < before {
        return Ok(false);
    }
    links.push(FieldLink {
        connection,
        database,
        left: from,
        right: to,
    });
    Ok(true)
}

pub fn remove_connection_links(links: &mut Vec<FieldLink>, connection: Uuid) -> usize {
    let before = links.len();
    links.retain(|link| link.connection != connection);
    before - links.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(table: &str, column: &str) -> Field {
        Field {
            table: table.into(),
            column: column.into(),
        }
    }

    #[test]
    fn bidirectional_queries_toggle_and_scope_isolation() {
        let conn_a = Uuid::new_v4();
        let conn_b = Uuid::new_v4();
        let mut links = Vec::new();

        let users_id = field("users", "id");
        let orders_uid = field("orders", "user_id");

        assert!(toggle_link(&mut links, conn_a, Some("main".into()), users_id.clone(), users_id.clone()).is_err());

        let added = toggle_link(
            &mut links,
            conn_a,
            Some("main".into()),
            users_id.clone(),
            orders_uid.clone(),
        )
        .unwrap();
        assert!(added);
        assert_eq!(field_label(&users_id), "users.id");

        // Bidirectional targets
        assert_eq!(
            linked_targets(&links, conn_a, Some("main"), "users", "id"),
            vec![orders_uid.clone()]
        );
        assert_eq!(
            linked_targets(&links, conn_a, Some("main"), "orders", "user_id"),
            vec![users_id.clone()]
        );
        assert_eq!(
            linked_columns_for_table(&links, conn_a, Some("main"), "users"),
            vec!["id".to_owned()]
        );

        // Database & connection isolation
        assert!(linked_targets(&links, conn_a, Some("other"), "users", "id").is_empty());
        assert!(linked_targets(&links, conn_b, Some("main"), "users", "id").is_empty());

        // Toggle reverse direction removes existing link
        let added_again = toggle_link(
            &mut links,
            conn_a,
            Some("main".into()),
            orders_uid.clone(),
            users_id.clone(),
        )
        .unwrap();
        assert!(!added_again);
        assert!(links.is_empty());

        // Cleanup by connection
        toggle_link(&mut links, conn_a, None, users_id, orders_uid).unwrap();
        assert_eq!(remove_connection_links(&mut links, conn_b), 0);
        assert_eq!(remove_connection_links(&mut links, conn_a), 1);
        assert!(links.is_empty());
    }
}
