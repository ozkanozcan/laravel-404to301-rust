use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("missing_urls", |table| {
            table.id();
            // The 404 path that was requested.
            table.string("url").unique();
            // The Referer header of the last request.
            table.string("referer").nullable();
            // The User-Agent of the last request.
            table.string("user_agent").nullable();
            // IPv4 or IPv6 address of the last requester.
            table.string("ip_address").length(45).nullable();
            // How many times this URL returned 404.
            table.big_integer("hit_count").default(1);
            // When this URL was last requested.
            table.timestamp("last_seen_at").nullable();
            table.timestamps();
        })
        .await
}
