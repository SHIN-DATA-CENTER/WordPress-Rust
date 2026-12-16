/** Public authoring interface, version 1. All strings in the definition are literal. */
type WprView = 'index' | 'front' | 'home' | 'archive' | 'category' | 'tag' | 'taxonomy'
  | 'author' | 'date' | 'search' | 'single' | 'page' | 'privacyPolicy' | 'singular' | 'attachment' | 'notFound';
interface WprTheme {
  apiVersion: 1;
  slug: string;
  name: string;
  version: string;
  author: string;
  description: string;
  /** Opt into WordPress-style view selection. Omit for legacy v1 fallbacks. */
  hierarchy?: 'wordpress';
  /** Exactly one {{content}}; optional {{sidebar}} once per full layout (not parts). */
  templates: {index:string} & Partial<Record<Exclude<WprView,'index'>, string>>;
  /** Extra layouts offered by the post editor, matched by opaque ID. */
  customTemplates?: readonly {
    name: string;
    title: string;
    postTypes: readonly string[];
    layout: string;
    hideTitle?: boolean;
    /** Page only. Replaces visible body; stored editor text is never deleted. */
    body?: { type: 'recentPosts'; count: number } | { type: 'contributors' } | { type: 'missingPage' };
  }[];
  /** Local insertable block patterns. Typed content only, never callbacks or HTML. */
  patterns?: readonly {
    slug: string;
    title: string;
    blocks: readonly (
      | { type: 'heading'; level: 1 | 2 | 3 | 4 | 5 | 6; text: string }
      | { type: 'paragraph'; text: string }
      | { type: 'details'; summary: string; text: string; open?: boolean }
      | { type: 'link'; text: string; href: string }
      | { type: 'button'; text: string; href?: string }
      /** Local search only. No callbacks, external action or hidden fields. */
      | { type: 'search'; label?: string; showLabel?: boolean; placeholder?: string;
          buttonText?: string; ariaLabel?: string; tagName?: 'form' | 'search';
          buttonUseIcon?: boolean; buttonPosition?: 'button-outside' | 'no-button' }
      /** Images stay unavailable until a local administrator reviews and publishes the set. */
      | { type: 'image'; file: string; sha256: string; alt: string }
      | { type: 'separator' }
    )[];
  }[];
  /** Shared structural fragments. Site-editor overrides take precedence. */
  parts?: Partial<Record<'header' | 'footer', string>>;
  style: string;
  assets?: Record<string,string>;
  notice?: string;
}
interface WprContext {
  readonly apiVersion: 1;
  readonly root: HTMLElement;
  readonly siteName: string;
  readonly base: string;
  readonly view: WprView;
  /** Present only while an assigned single-article template is in use. */
  readonly postTemplate?: string;
  readonly api: string;
  readonly theme: string;
}
type WprMount = (context: WprContext) => void | Promise<void>;
