/** Public authoring interface, version 1. All strings in the definition are literal. */
type WprView = 'index' | 'front' | 'archive' | 'search' | 'single' | 'page' | 'attachment' | 'notFound';
interface WprTheme {
  apiVersion: 1;
  slug: string;
  name: string;
  version: string;
  author: string;
  description: string;
  templates: {index:string} & Partial<Record<Exclude<WprView,'index'>, string>>;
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
  readonly api: string;
  readonly theme: string;
}
type WprMount = (context: WprContext) => void | Promise<void>;
