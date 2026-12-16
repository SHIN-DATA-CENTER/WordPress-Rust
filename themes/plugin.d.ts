/** Native WordPress-Rust plugin authoring contract. This is data, not executable code. */
interface WprPlugin {
  readonly api_version: 1;
  readonly id: string;
  readonly name: string;
  readonly version: string;
  readonly post_types?: Readonly<Record<string, string>>;
  readonly taxonomies?: Readonly<Record<string, {
    label: string;
    types: readonly string[];
    hierarchical?: boolean;
  }>>;
  readonly fields?: Readonly<Record<string, Readonly<Record<string, {
    label: string;
    type: 'string' | 'integer' | 'number' | 'boolean';
    public?: boolean;
    display?: boolean;
  }>>>>;
  /** Lowercase plugin-id/block-name. Server-rendered escaped text only. */
  readonly blocks?: Readonly<Record<string, {
    title: string;
    post_type: string;
    attributes?: Readonly<Record<string,string>>;
    template: string;
  }>>;
  readonly shortcodes?: Readonly<Record<string, {
    post_type: string;
    attributes?: Readonly<Record<string,string>>;
    /** Plain text; only {{title}}, {{attr:NAME}} and public {{meta:KEY}}. */
    template: string;
  }>>;
}
