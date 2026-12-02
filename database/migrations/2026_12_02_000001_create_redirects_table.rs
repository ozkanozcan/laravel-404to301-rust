use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("redirects", |table| {
            table.id();
            // Source path to match (for example /old-page).
            table.string("from_url").unique();
            // Destination URL or path.
            table.string("to_url");
            // HTTP redirect status code.
            table.small_integer("redirect_code").default(301);
            // How many times this rule redirected a request.
            table.big_integer("hits").default(0);
            // Whether this rule is currently active.
            table.boolean("is_active").default(true);
            // Optional note for administrators.
            table.string("note").nullable();
            table.timestamps();
        })
        .await
}
