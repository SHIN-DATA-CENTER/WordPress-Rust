/** @type {WprPlugin} */
export const plugin = {
  api_version: 1,
  id: 'notes',
  name: 'Article notes',
  version: '1.1.0',
  blocks: {
    'notes/article-label': {
      title: 'Article label',
      post_type: 'post',
      attributes: { label: 'Read' },
      template: '{{attr:label}}: {{title}}'
    }
  },
  shortcodes: {
    article_note: {
      post_type: 'post',
      attributes: { label: 'In this issue' },
      template: '{{attr:label}}: {{title}}'
    }
  }
};
