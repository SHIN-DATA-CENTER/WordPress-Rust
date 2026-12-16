//! WordPress 7.2 static math block saves: inputs are synthetic and no PHP,
//! TeX interpreter, browser profile or network service is involved.
mod common;
use common::Site;
use serde_json::{Value, json};

fn sample(body: &str) -> String {
    format!(
        r#"<!-- wp:math -->
<div class="wp-block-math"><math display="block">{body}</math></div>
<!-- /wp:math -->"#
    )
}

#[tokio::test]
async fn saved_equation_and_editable_annotation_survive_a_restart_without_reinterpreting_tex() {
    let metadata: Value =
        serde_json::from_str(include_str!("../wp-includes/blocks/math/block.json")).unwrap();
    assert_eq!(
        metadata["attributes"]["latex"]["selector"],
        r#"math annotation[encoding="application/x-tex"]"#
    );
    assert_eq!(metadata["attributes"]["mathML"]["source"], "html");
    let mut s = Site::new(true);
    let a = s.admin().await;
    let notation = r#"<mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>±</mo><msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow>"#;
    let source = sample(&format!(
        r#"<semantics>{notation}<annotation encoding="application/x-tex">x=\frac{{\pm\sqrt{{b^2}}}}{{2a}}</annotation></semantics>"#
    ));
    let post = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Math","content":source,"slug":"math","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    s.reset_server();
    let a = s.admin().await;
    let id = &post["id"];
    let current = s
        .api(&a, "GET", &format!("posts/{id}?context=edit"), Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(current["content"]["raw"], source);
    let rest = s
        .visit(&format!("/wp-json/wp/v2/posts/{id}"))
        .await
        .expect(200)
        .json();
    let public = s.visit("/math/").await.expect(200).text();
    for html in [rest["content"]["rendered"].as_str().unwrap(), &public] {
        assert!(html.contains(notation), "{html}");
        assert!(
            html.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#)
        );
        assert!(
            !html.contains("wpr-control-")
                && !html.contains("annotation")
                && !html.contains("\\frac")
        );
    }
    let spec = s
        .api(&a, "GET", "block-types/core/math", Value::Null)
        .await
        .expect(200)
        .json();
    assert_eq!(spec["is_dynamic"], false);
}

#[tokio::test]
async fn static_math_in_synced_patterns_remains_inert_and_has_a_readable_text_fallback() {
    let s = Site::new(true);
    let a = s.admin().await;
    let markup=[
        sample(r#"<semantics><annotation encoding="application/x-tex">x &lt; y &amp; z [caption]n[/caption] :)</annotation></semantics>"#),
        sample(r#"<semantics><menclose><mi>u</mi></menclose><annotation encoding="application/x-tex">\boxed{u}</annotation></semantics>"#),
        sample(r#"<mtable><mtr><mtd><mi mathvariant="normal" class="not-copied">t</mi></mtd><mtd><mtext> :) </mtext></mtd></mtr></mtable>"#),
        r#"<!-- wp:math {"latex":"Old fallback"} /-->"#.into(),
    ].join("\n\n");
    let block = s
        .api(
            &a,
            "POST",
            "blocks",
            json!({"title":"Shared","status":"publish","content":markup}),
        )
        .await
        .expect(201)
        .json();
    let source = format!(r#"<!-- wp:block {{"ref":{}}} /-->"#, block["id"]);
    s.api(
        &a,
        "POST",
        "pages",
        json!({"title":"Formula","content":source,"slug":"formula","status":"publish"}),
    )
    .await
    .expect(201);
    let html = s.visit("/formula/").await.expect(200).text();
    for expected in [
        "<code>x &lt; y &amp; z [caption]n[/caption] :)</code>",
        r#"<code>\boxed{u}</code>"#,
        r#"<mi mathvariant="normal">t</mi>"#,
        "<mtext> :) </mtext>",
        "<code>Old fallback</code>",
    ] {
        assert!(html.contains(expected), "missing {expected}: {html}");
    }
    assert!(
        !html.contains("not-copied")
            && !html.contains("menclose")
            && !html.contains("wpr-control-")
    );
}

#[tokio::test]
async fn unsupported_markup_never_widens_the_general_html_policy_or_prevents_further_blocks() {
    let s = Site::new(true);
    let a = s.admin().await;
    let mut markup = [
        "<math><mi>not a block</mi></math>".to_owned(),
        sample("<mfrac><mi>numerator only</mi></mfrac>"),
        sample(r#"<mi xmlns="urn:other">no external namespace</mi>"#),
        sample(&format!(
            "{}<mi>too deep</mi>{}",
            "<mrow>".repeat(40),
            "</mrow>".repeat(40)
        )),
        sample(&"<mn>1</mn>".repeat(1100)),
        sample(&format!("<mtext>{}</mtext>", "y".repeat(65_536))),
    ]
    .join("\n\n");
    markup.push_str(&sample(r#"<mrow><mi>b</mi><mo>&lt;</mo><mn>6</mn></mrow>"#));
    markup.push_str("<!-- wp:paragraph --><p>After math</p><!-- /wp:paragraph -->");
    let post = s
        .api(
            &a,
            "POST",
            "posts",
            json!({"title":"Bounded","content":markup,"slug":"bounded","status":"publish"}),
        )
        .await
        .expect(201)
        .json();
    assert_eq!(post["content"]["raw"], markup);
    let html = s.visit("/bounded/").await.expect(200).text();
    assert_eq!(html.matches("<math ").count(), 1);
    assert!(!html.contains("<math>") && !html.contains("urn:other"));
    assert!(
        html.contains("<mi>b</mi><mo>&lt;</mo><mn>6</mn>") && html.contains("<p>After math</p>")
    );
}
