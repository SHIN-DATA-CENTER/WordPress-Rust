//! Package pinned WordPress browser libraries, block schemas and literal patterns. PHP is never evaluated, and files
//! from uploads or the runtime site directory cannot become part of these outputs.
#[path = "build_support/icons.rs"]
mod icons;
use std::{env, fs, path::PathBuf};
fn read(path: &str) -> String {
    println!("cargo:rerun-if-changed={path}");
    fs::read_to_string(path).unwrap_or_else(|e| panic!("Unable to read {path}: {e}"))
}

/// The six local query patterns are literal strings in the pinned release.
/// Reject any changed syntax rather than interpreting a PHP expression or
/// bundling a file containing executable source in the runtime package.
fn query_patterns(out: &std::path::Path) {
    for key in [
        "standard",
        "medium",
        "small",
        "grid",
        "large-title",
        "offset",
    ] {
        let slug = format!("query-{key}-posts");
        let path = format!("wp-includes/block-patterns/{slug}.php");
        assert!(fs::symlink_metadata(&path).unwrap().is_file());
        let source = read(&path).replace("\r\n", "\n");
        let (_, tail) = source
            .split_once("'title'      => _x( '")
            .expect("Pinned query pattern title");
        let (title, _) = tail
            .split_once("', 'Block pattern title' ),")
            .expect("Literal pattern title");
        let (_, tail) = source
            .split_once("'content'    => '")
            .expect("Pinned query pattern body");
        let body = tail
            .trim_end()
            .strip_suffix("',\n);")
            .expect("Literal pattern body");
        assert!(title.len() <= 100 && title.chars().all(|c| c.is_ascii_alphabetic() || c == ' '));
        assert!(
            body.starts_with("<!-- wp:")
                && body.len() <= 32_768
                && !body.contains(['\'', '\\', '\0'])
                && !body.contains("<?")
                && !body.contains("?>")
        );
        fs::write(out.join(format!("{slug}.html")), body).unwrap();
        fs::write(out.join(format!("{slug}.txt")), title).unwrap();
    }
}

fn main() {
    println!(
        "cargo:rustc-env=WPR_TARGET={}",
        env::var("TARGET").expect("Cargo target")
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Dependency order in wp-includes/assets/script-loader-packages.php (WP 7.2).
    let mut js = String::from(
        "/*! WordPress 7.2 browser packages, GPL-2.0-or-later; see license.txt */\nwindow.wp = window.wp || {};\n",
    );
    for item in [
        "vendor/react",
        "vendor/react-dom",
        "vendor/react-jsx-runtime",
        "dom-ready",
        "hooks",
        "i18n",
        "a11y",
        "private-apis",
        "url",
        "api-fetch",
        "autop",
        "blob",
        "block-serialization-default-parser",
        "deprecated",
        "dom",
        "escape-html",
        "element",
        "is-shallow-equal",
        "keycodes",
        "priority-queue",
        "undo-manager",
        "compose",
        "redux-routine",
        "data",
        "html-entities",
        "rich-text",
        "shortcode",
        "warning",
        "blocks",
        "vendor/moment",
        "date",
        "primitives",
        "theme",
        "components",
        "keyboard-shortcuts",
        "preferences-persistence",
        "preferences",
        "commands",
        "notices",
        "style-engine",
        "token-list",
        "upload-media",
        "block-editor",
        "core-data",
        "patterns",
        "server-side-render",
        "wordcount",
        "block-library",
        "format-library",
    ] {
        // Resolve the optional browser-side math format module locally.
        js.push_str(
            &read(&format!("wp-includes/js/dist/{item}.min.js")).replace(
                r#"import("@wordpress/latex-to-mathml")"#,
                r#"import("./editor-latex.js")"#,
            ),
        );
        js.push_str("\n;\n");
    }
    js.push_str(&read("assets/block-focus.js"));
    js.push_str("\n;\n");
    js.push_str(&read("assets/editor.js"));
    fs::write(out.join("editor.js"), js).unwrap();
    let mut css = String::new();
    for item in [
        "components/style",
        "block-library/style",
        "block-library/editor",
        "block-editor/style",
        "block-editor/content",
        "format-library/style",
    ] {
        css.push_str(&read(&format!("wp-includes/css/dist/{item}.min.css")));
        css.push('\n');
    }
    css.push_str(&read("assets/editor.css"));
    fs::write(out.join("editor.css"), css).unwrap();

    query_patterns(&out);
    icons::compile(&out);
    // REST schema source: official JSON data as shipped, without reading PHP.
    let mut metadata = vec![];
    for entry in fs::read_dir("wp-includes/blocks").unwrap() {
        let folder = entry.unwrap();
        if !folder.file_type().unwrap().is_dir() {
            continue;
        }
        let file = folder.path().join("block.json");
        if file.is_file() && !file.is_symlink() {
            metadata.push(read(file.to_str().unwrap()));
        }
    }
    metadata.sort();
    fs::write(
        out.join("block-types.json"),
        format!("[{}]", metadata.join(",")),
    )
    .unwrap();
}
