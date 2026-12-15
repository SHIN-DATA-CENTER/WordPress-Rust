/** @type {WprPlugin} */
export const plugin = {
  api_version: 1,
  id: 'notes',
  name: 'Article notes',
  version: '1.0.0',
  shortcodes: {
    article_note: {
      post_type: 'post',
      attributes: { label: 'In this issue' },
      template: '{{attr:label}}: {{title}}'
    }
  }
};
