/// <reference path="../plugin.d.ts" />
export const plugin = {
  "api_version": 1,
  "id": "library",
  "name": "Library",
  "version": "1.2.0",
  "post_types": { "book": "Books" },
  "taxonomies": {
    "genre": { "label": "Genres", "types": ["book"], "hierarchical": true }
  },
  "blocks": {
    "library/book-number": {
      "title": "Book number",
      "post_type": "book",
      "attributes": { "label": "ISBN" },
      "template": "{{attr:label}}: {{meta:isbn}}"
    },
    "library/source": {
      "title": "Reading source",
      "post_type": "post",
      "template": "{{title}} · {{meta:source}}"
    }
  },
  "shortcodes": {
    "book_isbn": {
      "post_type": "book",
      "attributes": { "label": "ISBN" },
      "template": "{{attr:label}}: {{meta:isbn}}"
    },
    "reading_source": {
      "post_type": "post",
      "template": "{{title}} · {{meta:source}}"
    }
  },
  "fields": {
    "book": {
      "isbn": { "label": "ISBN", "type": "string", "public": true, "display": true },
      "year": { "label": "Edition year", "type": "integer", "public": true, "display": true },
      "recommended": { "label": "Recommended", "type": "boolean", "public": true },
      "review_score": { "label": "Editorial score", "type": "number" }
    },
    "post": {
      "source": { "label": "Source", "type": "string", "public": true, "display": true }
    }
  }
} as const satisfies WprPlugin;
