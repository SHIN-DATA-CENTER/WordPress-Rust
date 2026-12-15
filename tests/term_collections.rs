mod common;
use common::{BASE, Client, Reply, Site};
use serde_json::{Value, json};
use wordpress_rust::{auth, data::Data, db, extensions, terms};

fn seeded() -> Site {
    let s = Site::new(true);
    let db = s.db();
    for (id, tax, name, slug, description, parent) in [
        (2, "category", "Travel", "travel", "Guide", 0),
        (3, "category", "East", "east", "Travel", 2),
        (4, "category", "Tokyo", "tokyo", "City", 3),
        (5, "category", "Unused", "unused", "None", 2),
        (6, "category", "Forest", "forest", "Nature", 2),
        (7, "post_tag", "Shinjuku", "tokyo-west", "B", 0),
        (8, "post_tag", "日本", "日本", "A", 0),
        (9, "post_tag", "Ghost", "ghost", "C", 0),
    ] {
        assert_eq!(
            terms::insert(&db, tax, name, slug, description, parent).unwrap(),
            id
        );
    }
    db.execute_batch(
        "UPDATE wp_terms SET term_group=CASE term_id WHEN 7 THEN 12 WHEN 8 THEN 9 ELSE 1 END;
        INSERT INTO wp_posts(post_type,post_author,post_name,post_status) VALUES
        ('post',1,'first','publish'),('post',1,'second','publish'),('post',1,'draft','draft'),
        ('post',1,'private','private'),('page',1,'page','publish'),('post',1,'protected','publish');
        INSERT INTO post_passwords(post_id,password_hash) VALUES(6,'not-a-credential');",
    )
    .unwrap();
    for (id, categories, tag) in [
        (1, &[4, 6][..], 7),
        (2, &[4], 8),
        (3, &[5], 9),
        (4, &[5], 9),
        (6, &[4], 7),
    ] {
        terms::assign(&db, id, "category", categories).unwrap();
        terms::assign(&db, id, "post_tag", &[tag]).unwrap();
    }
    s
}

fn ids(reply: &Reply) -> Vec<i64> {
    reply
        .expect(200)
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect()
}
async fn read(site: &Site, route: &str) -> Reply {
    site.api(&Client::default(), "GET", route, Value::Null)
        .await
}

#[tokio::test]
async fn hierarchy_and_declared_parent_filter_precede_totals_and_pagination() {
    let s = seeded();
    let url = "categories?hide_empty=true&orderby=id&per_page=2&_fields=id,count";
    let first = read(&s, url).await;
    assert_eq!(
        first.expect(200).json(),
        json!([{"id":2,"count":0},{"id":3,"count":0}])
    );
    assert_eq!(first.headers["x-wp-total"], "4");
    assert_eq!(first.headers["x-wp-totalpages"], "2");
    let link = first.headers["link"].to_str().unwrap();
    assert!(
        link.contains("hide_empty=true")
            && link.contains("page=2")
            && link.contains(r#"rel="next""#)
    );
    let next = link
        .split_once('<')
        .unwrap()
        .1
        .split_once('>')
        .unwrap()
        .0
        .strip_prefix(BASE)
        .unwrap();
    let last = s.visit(next).await;
    assert_eq!(
        last.expect(200).json(),
        json!([{"id":4,"count":3},{"id":6,"count":1}])
    );
    assert!(
        last.headers["link"]
            .to_str()
            .unwrap()
            .contains(r#"rel="prev""#)
    );
    let head = s.api(&Client::default(), "HEAD", url, Value::Null).await;
    assert!(head.expect(200).bytes.is_empty());
    assert_eq!(head.headers["x-wp-total"], "4");
    assert_eq!(head.headers["link"], first.headers["link"]);
    for (route, want) in [
        ("categories?parent=0&hide_empty=1", vec![2]),
        ("categories?parent=2&hide_empty=1", vec![3, 6]),
        ("categories?parent=2&orderby=id", vec![3, 5, 6]),
        ("categories?parent=2&hide_empty=1&search=east", vec![3]),
        ("tags?hide_empty=true&parent=2&orderby=id", vec![7, 8]),
        ("tags?hide_empty=true&offset=1&orderby=id", vec![8]),
    ] {
        assert_eq!(ids(&read(&s, route).await), want, "{route}");
    }
}

#[tokio::test]
async fn terms_honor_inclusion_precedence_slug_normalization_and_explicit_direction() {
    let s = seeded();
    for (route, want) in [
        (
            "tags?include=9,8,7,9&exclude=8&orderby=include",
            vec![9, 8, 7],
        ),
        (
            "tags?include[]=9&include[]=8&include[]=7&orderby=include&order=desc",
            vec![7, 8, 9],
        ),
        (
            "tags?slug[]=Ghost&slug[]=Tokyo+West&slug[]=ghost&orderby=include_slugs&order=desc",
            vec![7, 9],
        ),
        ("tags?slug=%25E6%2597%25A5%25E6%259C%25AC", vec![8]),
        ("tags?exclude=7&orderby=description", vec![8, 9]),
        ("tags?orderby=count&order=desc", vec![7, 8, 9]),
        ("tags?orderby=term_group", vec![9, 8, 7]),
        ("tags?search=kyo-w", vec![7]),
        ("tags?search=shINJ", vec![7]),
        ("tags?search=%25", vec![]),
        ("categories?slug=tokyo&search=ky", vec![4]),
    ] {
        assert_eq!(ids(&read(&s, route).await), want, "{route}");
    }
    for route in [
        "categories?parent=-1",
        "categories?parent[]=1",
        "tags?orderby=unknown",
        "tags?orderby=include&include=7&order=sideways",
        "tags?search[]=bad",
        "tags?orderby[]=name",
        "tags?order[]=asc",
        "tags?hide_empty=maybe",
        "tags?context[]=view",
        "tags?per_page=101",
        "tags?include=not-an-id",
    ] {
        read(&s, route).await.expect(400);
    }
}

#[tokio::test]
async fn post_filters_respect_type_read_access_and_direct_assignments() {
    let s = seeded();
    let admin = s.admin().await;
    let password = auth::random();
    let writer_id=s.api(&admin,"POST","users",json!({"username":"writer","email":"writer@example.test","password":password,"roles":["author"]})).await.expect(201).json()["id"].as_i64().unwrap();
    s.db()
        .execute("UPDATE wp_posts SET post_author=? WHERE ID=3", [writer_id])
        .unwrap();
    let writer = s.login("writer", &password).await;
    assert_eq!(ids(&read(&s, "categories?post=1&orderby=id").await), [4, 6]);
    assert_eq!(ids(&read(&s, "tags?post=6").await), [7]); // Protected posts still expose taxonomy.
    assert_eq!(ids(&read(&s, "tags?post=0&orderby=id").await), [7, 8, 9]);
    for route in ["tags?post=3", "tags?post=4", "tags?post=5"] {
        assert_eq!(
            read(&s, route).await.expect(401).json()["code"],
            "rest_forbidden_context"
        );
    }
    assert_eq!(
        read(&s, "tags?post=9999").await.expect(400).json()["code"],
        "rest_post_invalid_id"
    );
    s.api(&writer, "GET", "tags?post=4", Value::Null)
        .await
        .expect(403);
    s.api(&admin, "GET", "categories?post=5", Value::Null)
        .await
        .expect(403);
    s.api(&writer, "GET", "tags?context=edit&post=3", Value::Null)
        .await
        .expect(403);
    let own = s
        .api(&writer, "GET", "tags?post=3&hide_empty=true", Value::Null)
        .await;
    assert_eq!(ids(&own), [9]);
    assert_eq!(own.json()[0]["count"], 0);
    assert_eq!(own.headers["x-wp-total"], "1");
    let private = s
        .api(
            &admin,
            "GET",
            "categories?context=edit&post=4&hide_empty=true",
            Value::Null,
        )
        .await;
    assert_eq!(ids(&private), [5]);
    assert_eq!(private.json()[0]["count"], 0);
}

#[tokio::test]
async fn links_and_selected_parent_embeds_are_bounded_and_navigable() {
    let s = seeded();
    let term = read(&s, "categories/4?_embed=up").await.expect(200).json();
    let links = &term["_links"];
    let api = format!("{BASE}/wp-json/wp/v2");
    for (rel, path) in [
        ("about", "taxonomies/category"),
        ("self", "categories/4"),
        ("collection", "categories"),
        ("up", "categories/3"),
        ("wp:post_type", "posts?categories=4"),
    ] {
        assert_eq!(links[rel][0]["href"], format!("{api}/{path}"));
        read(&s, path).await.expect(200);
    }
    assert_eq!(links["up"][0]["embeddable"], true);
    let parent = &term["_embedded"]["up"][0];
    assert_eq!(parent["id"], 3);
    assert_eq!(
        parent["_links"]["up"][0]["href"],
        format!("{api}/categories/2")
    );
    for omitted in ["parent", "count", "description", "_embedded", "meta"] {
        assert!(parent.get(omitted).is_none());
    }
    let projected = read(
        &s,
        "categories?parent=3&_embed&_fields=id,_embedded.up.name",
    )
    .await
    .expect(200)
    .json();
    assert_eq!(
        projected,
        json!([{"id":4,"_embedded":{"up":[{"name":"East"}]}}])
    );
    let unrequested = read(&s, "categories/4?_embed=author")
        .await
        .expect(200)
        .json();
    assert!(unrequested.get("_embedded").is_none());
    let flat = read(&s, "tags/7?_embed").await.expect(200).json();
    assert!(flat.get("parent").is_none() && flat["_links"].get("up").is_none());
    assert_eq!(
        flat["_links"]["wp:post_type"][0]["href"],
        format!("{api}/posts?tags=7")
    );
}

#[tokio::test]
async fn subsite_resource_links_and_embedded_parents_stay_with_their_database() {
    let s = seeded();
    let root = format!("{BASE}/sites/journal");
    let path = db::site_path(s.temp.path(), "journal").unwrap();
    let mut settings = Data::default();
    settings.set("title", "Journal");
    settings.set("user", "localadmin");
    settings.set("email", "local@example.test");
    settings.set("empty", true);
    db::install(&path, &root, &settings, &auth::random()).unwrap();
    let db = db::open(&path, false).unwrap();
    let parent = terms::insert(&db, "category", "Local", "local", "", 0).unwrap();
    for name in ["news", "photos"] {
        terms::insert(&db, "category", name, name, "", parent).unwrap();
    }
    let reply = s
        .visit("/sites/journal/wp-json/wp/v2/categories?parent=2&_embed=up&per_page=1")
        .await;
    let page = reply.expect(200).json();
    let next = reply.headers["link"].to_str().unwrap();
    assert!(next.starts_with(&format!("<{root}/wp-json/wp/v2/categories?")));
    assert_eq!(page[0]["_embedded"]["up"][0]["name"], "Local");
    assert_eq!(page[0]["link"], format!("{root}/category/local/news/"));
    s.visit("/sites/journal/category/local/news/")
        .await
        .expect(200);
    s.visit("/sites/journal/category/news/").await.expect(200);
    for rel in ["self", "collection", "about", "up", "wp:post_type"] {
        assert!(
            page[0]["_links"][rel][0]["href"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{root}/wp-json/wp/v2/"))
        );
    }
    let both = s
        .visit(
            "/sites/journal/wp-json/wp/v2/categories?parent=2&_embed=up&_fields=_embedded.up.name",
        )
        .await;
    assert_eq!(
        both.expect(200).json(),
        json!([{"_embedded":{"up":[{"name":"Local"}]}},{"_embedded":{"up":[{"name":"Local"}]}}])
    );
}

#[tokio::test]
async fn active_custom_taxonomy_links_all_registered_types_and_filters_its_hierarchy() {
    let s = seeded();
    let admin = s.admin().await;
    let manifest = json!({"api_version":1,"id":"library","name":"Library","version":"1","post_types":{"book":"Books"},"taxonomies":{"genre":{"label":"Genres","types":["book","page"],"hierarchical":true}}});
    extensions::install(&s.db(), &serde_json::to_vec(&manifest).unwrap()).unwrap();
    s.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"active"}),
    )
    .await
    .expect(200);
    for (name, parent) in [("Fiction", 0), ("Sci-Fi", 10)] {
        s.api(
            &admin,
            "POST",
            "genre",
            json!({"name":name,"parent":parent}),
        )
        .await
        .expect(201);
    }
    let book = s
        .api(
            &admin,
            "POST",
            "book",
            json!({"title":"An orbit","status":"publish","genre":[11]}),
        )
        .await
        .expect(201)
        .json();
    let id = book["id"].as_i64().unwrap();
    let response = read(&s, &format!("genre?post={id}&_embed=up")).await;
    assert_eq!(ids(&response), [11]);
    let term = &response.json()[0];
    assert_eq!(term["_embedded"]["up"][0]["name"], "Fiction");
    let kinds = term["_links"]["wp:post_type"].as_array().unwrap();
    assert_eq!(kinds.len(), 2);
    for (i, path) in ["book?genre=11", "pages?genre=11"].iter().enumerate() {
        assert_eq!(kinds[i]["href"], format!("{BASE}/wp-json/wp/v2/{path}"));
        read(&s, path).await.expect(200);
    }
    assert_eq!(ids(&read(&s, "genre?hide_empty=1&parent=0").await), [10]);
    assert_eq!(
        ids(&read(&s, "genre?hide_empty=1&include=11,10&orderby=include").await),
        [11, 10]
    );
    read(&s, &format!("categories?post={id}")).await.expect(401);
    read(&s, "genre?post=1").await.expect(401);
    s.api(
        &admin,
        "POST",
        "plugins/library",
        json!({"status":"inactive"}),
    )
    .await
    .expect(200);
    read(&s, "genre").await.expect(404);
}
