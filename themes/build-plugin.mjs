// Compile declarative source to an inert JSON manifest. Never execute or
// resolve author code, inherit a project tsconfig or transpile a JS module.
import ts from 'typescript';
import { lstatSync,readFileSync,writeFileSync } from 'node:fs';
import { dirname,extname,join,resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { literal } from './build.mjs';

const here=dirname(fileURLToPath(import.meta.url));
const limit=128*1024;
function ordinary(path){
  // The destination must be in an existing local directory. Do not traverse
  // source or parent symlinks, including directory junctions on Windows.
  for(let node=path;;node=dirname(node)){
    const stat=lstatSync(node);
    if(stat.isSymbolicLink()) throw new Error('Expected ordinary local paths.');
    if(node===dirname(node)) return;
  }
}
function checkType(definition){
  // Type-check a synthetic literal, not user statements or annotations.
  // In particular, source comments cannot opt out of this structural check.
  const filename=join(here,'.wpr-manifest-check.ts');
  const options={target:ts.ScriptTarget.ES2022,strict:true,types:[],skipLibCheck:true,noResolve:true,noEmit:true};
  const host=ts.createCompilerHost(options);
  const source=host.getSourceFile.bind(host);
  host.getSourceFile=(file,...args)=>resolve(file)===filename
    ? ts.createSourceFile(filename,'const manifest: WprPlugin = '+JSON.stringify(definition)+';',options.target,true)
    : source(file,...args);
  const program=ts.createProgram([filename,join(here,'plugin.d.ts')],options,host);
  const errors=ts.getPreEmitDiagnostics(program);
  if(errors.length) throw new Error('Invalid WprPlugin: '+ts.flattenDiagnosticMessageText(errors[0].messageText,' '));
}
export function buildPlugin(input,output){
  const file=resolve(input);
  if(!['.ts','.js'].includes(extname(file))||file.endsWith('.d.ts')) throw new Error('Expected a .ts or .js definition.');
  ordinary(file);
  const stat=lstatSync(file);
  if(!stat.isFile()||stat.size>limit) throw new Error('Use an ordinary file up to 128 KiB.');
  const text=new TextDecoder('utf-8',{fatal:true}).decode(readFileSync(file));
  const tree=ts.createSourceFile(file,text,ts.ScriptTarget.ES2022,true);
  const [node]=tree.statements;
  if(tree.parseDiagnostics.length || tree.statements.length!==1 || !ts.isVariableStatement(node)
     || node.modifiers?.length!==1 || node.modifiers[0].kind!==ts.SyntaxKind.ExportKeyword
     || !(node.declarationList.flags & ts.NodeFlags.Const) || node.declarationList.declarations.length!==1){
    throw new Error('Use just export const plugin = { ... };');
  }
  const [decl]=node.declarationList.declarations;
  if(!ts.isIdentifier(decl.name)||decl.name.text!=='plugin'||!decl.initializer) throw new Error('Expected an exported plugin literal.');
  const definition=literal(decl.initializer);
  checkType(definition);
  const json=JSON.stringify(definition,null,2)+'\n';
  if(Buffer.byteLength(json)>limit) throw new Error('Manifest exceeds 128 KiB.');
  if(output){
    const target=resolve(output);
    if(!target.endsWith('.wpr-plugin.json')) throw new Error('Use a new .wpr-plugin.json output.');
    ordinary(dirname(target));
    writeFileSync(target,json,{encoding:'utf8',flag:'wx'});
  }
  return json;
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  if(process.argv.length!==4) throw new Error('Usage: node build-plugin.mjs plugin.ts fresh.wpr-plugin.json');
  buildPlugin(process.argv[2],process.argv[3]);
}
