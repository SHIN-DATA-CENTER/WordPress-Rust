/* Pinned WordPress 7.2 Gutenberg, mounted only on demand in the authenticated editor. */
(() => {
  'use strict';
  const { element, blocks, blockEditor, blockLibrary, components, apiFetch } = window.wp;
  const { createElement: h, createRoot, useState, Component } = element;
  const { BlockEditorProvider, BlockList, BlockTools, WritingFlow, ObserveTyping, BlockToolbar } = blockEditor;
  const { SlotFillProvider, Popover } = components;
  const { root, nonce } = document.body.dataset;
  const api = new URL(root + '/wp-json/', location.origin);
  apiFetch.use(apiFetch.createRootURLMiddleware(api.href));
  apiFetch.use(apiFetch.createNonceMiddleware(nonce));
  apiFetch.setFetchHandler(options => {
    const target = new URL(options.url || options.path, location.origin);
    if (target.origin !== api.origin || !target.pathname.startsWith(api.pathname) ||
        !['GET','HEAD','OPTIONS'].includes((options.method || 'GET').toUpperCase())) {
      return Promise.reject(new Error('Unsupported editor request.'));
    }
    return fetch(target, { credentials:'same-origin', redirect:'error', headers:options.headers, signal:options.signal })
      .then(async res => {
        if (!res.ok) throw await res.json();
        return options.parse === false ? res : res.json();
      });
  });
  blockLibrary.registerCoreBlocks();
  const names = ['paragraph','heading','quote','pullquote','list','list-item','code',
    'preformatted','verse','separator','spacer','details','table','group','columns','column',
    'buttons','button','image','gallery'].map(name => 'core/' + name);
  const settings = {
    allowedBlockTypes: names, hasFixedToolbar:true, canLockBlocks:false, enableOpenverseMediaCategory:false,
    disableCustomColors:true, disableCustomFontSizes:true, supportsLayout:false,
    __experimentalCanUserUseUnfilteredHTML:false
  };
  const supported = items => items.every(block =>
    block.isValid && names.includes(block.name) && supported(block.innerBlocks));
  function InsertButtons({photos,commands}){
    const [index,choose] = useState(0);
    const image=photos[index];
    const { insertBlocks } = wp.data.useDispatch(blockEditor.store);
    const { getBlockCount } = wp.data.useSelect(blockEditor.store);
    // Dispatch through the mounted provider. Writing to the source textarea
    // here would be overwritten by the next React commit.
    element.useLayoutEffect(()=>{
      commands.insertImages=items=>{
        const images=items.map(attrs=>blocks.createBlock('core/image',attrs));
        const next=images.length===1?images[0]:blocks.createBlock('core/gallery',{linkTo:'none',sizeSlug:'full'},images);
        insertBlocks([next],getBlockCount(),'');
        return true;
      };
      return ()=>{delete commands.insertImages;};
    },[commands,getBlockCount,insertBlocks]);
    const add = (kind, label, attr, inner) => h('button', {
      type:'button', className:'outline', onClick:() => insertBlocks([blocks.createBlock(kind, attr, inner)], getBlockCount(), '')
    }, label);
    return h('div',{className:'wpr-add',role:'group','aria-label':'Insert block'},
          add('core/paragraph','+ Paragraph'),add('core/heading','+ Heading'),
          add('core/list','+ List',{},[blocks.createBlock('core/list-item')]),
          add('core/quote','+ Quote',{},[blocks.createBlock('core/paragraph')]),
          add('core/code','+ Code'),add('core/separator','+ Rule'),
          image && h('select',{'aria-label':'Library image',value:index,onChange:e=>choose(Number(e.target.value))},
            photos.map((item,i)=>h('option',{key:item.id,value:i},item.title.rendered || 'Image '+item.id))),
          image && add('core/image','+ Image',{id:image.id,url:image.source_url,alt:image.alt_text || '',sizeSlug:'full',linkDestination:'none'}));
  }
  function Editor({initial, area, photos, commands, focus}) {
    const [value, change] = useState(initial);
    // Do not serialize from inside a Redux subscriber. WordPress save filters
    // may read other stores, so update the source only after React commits.
    element.useLayoutEffect(() => {
      if (value !== initial) {
        if (focus) {
          if (!supported(value)) throw new Error('This edit would introduce an unsupported block. Use the source editor.');
          focus.commit(blocks.serialize(value));
          return;
        }
        area.value = blocks.serialize(value);
        area.dispatchEvent(new Event('input',{bubbles:true}));
      }
    }, [area, initial, value, focus]);
    return h(SlotFillProvider, null,
      h(BlockEditorProvider, {value, onInput:change, onChange:change, settings},
        !focus?.nested && h(InsertButtons,{photos,commands}),
        focus && h('p',{className:'wpr-focus-note',role:'status'},'Editing '+focus.name+' only. Save still saves the whole document.'),
        h('div',{className:'wpr-toolbar'},h(BlockToolbar)),
        h('div',{className:'wpr-canvas editor-styles-wrapper'},
          h(BlockTools,null,h(WritingFlow,null,h(ObserveTyping,null,h(BlockList))))),
        h(Popover.Slot)));
  }
  class Boundary extends Component {
    state = { error:false };
    static getDerivedStateFromError() {return {error:true};}
    componentDidCatch(e) {this.props.report(e);}
    render() {return this.state.error ? null : this.props.children;}
  }
  window.wprMount = (container, area, report, photos=[], focus=null) => {
    const source = focus ? focus.read() : area.value;
    let value = [];
    if (source.trim()) {
      if (!source.trimStart().startsWith('<!-- wp:')) {
        throw new Error('Classic HTML stays in source mode. Use block markup to switch to visual editing.');
      }
      value = blocks.parse(source);
      if (!value.length || !supported(value) || (focus && (value.length !== 1 || value[0].name !== focus.name))) {
        throw new Error('Unsupported or invalid block. Source was left unchanged.');
      }
    } else value = [blocks.createBlock('core/paragraph')];
    const renderRoot = createRoot(container);
    const close=()=>renderRoot.unmount();
    renderRoot.render(h(Boundary,{report},h(Editor,{initial:value,area,photos,commands:close,focus})));
    return close;
  };
})();
