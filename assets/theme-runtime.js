// The server emits meaningful HTML first. Only a trusted, installed local module can enhance it.
const root = document.querySelector('body[data-theme-module]');
if (root) {
  const modulePath = root.dataset.themeModule;
  const origin = location.origin;
  const src = new URL(modulePath, origin);
  if (src.origin === origin && /^\/(?:sites\/[a-z0-9-]+\/)?assets\/themes\/[a-z0-9-]+\/[a-f0-9]{64}\/theme\.js$/.test(src.pathname)) {
    try {
      const { mount } = await import(src.href);
      const context = Object.freeze({
        apiVersion: 1, root, siteName: root.dataset.siteName,
        base: root.dataset.base, api: root.dataset.base + '/wp-json/wp/v2/',
        view: root.dataset.view, theme: root.dataset.theme,
        postTemplate: root.dataset.postTemplate
      });
      await mount(context);
      root.dataset.mounted = 'true';
      root.dispatchEvent(new CustomEvent('wpr:mounted', { detail: { theme: context.theme } }));
    } catch {
      // No remote error reporting. The Rust-rendered document stays functional.
      root.dataset.mounted = 'false';
    }
  }
}
