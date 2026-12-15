// Project-maintained build tool. Parse author metadata as data, never import or execute it.
import ts from 'typescript';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, extname, resolve, basename } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const config = {
  module: ts.ModuleKind.ES2022,
  target: ts.ScriptTarget.ES2022,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
  strict: true, allowJs: true, checkJs: true, noEmit: true, types: [],
  skipLibCheck: true, removeComments: true, noResolve: true, newLine: ts.NewLineKind.LineFeed
};

export function literal(node) {
  if (ts.isSatisfiesExpression(node) || ts.isAsExpression(node) || ts.isParenthesizedExpression(node)) {
    return literal(node.expression);
  }
  if (ts.isArrayLiteralExpression(node)) return node.elements.map(literal);
  if (node.kind===ts.SyntaxKind.TrueKeyword || node.kind===ts.SyntaxKind.FalseKeyword) {
    return node.kind===ts.SyntaxKind.TrueKeyword;
  }
  if (ts.isObjectLiteralExpression(node)) {
    const result = Object.create(null);
    for (const prop of node.properties) {
      if (!ts.isPropertyAssignment(prop) ||
          !(ts.isIdentifier(prop.name) || ts.isStringLiteral(prop.name))) throw new Error('Use literal named properties only.');
      const name = prop.name.text;
      if (['__proto__', 'constructor', 'prototype'].includes(name) || Object.hasOwn(result, name)) throw new Error('Invalid or repeated package property.');
      result[name] = literal(prop.initializer);
    }
    return result;
  }
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text;
  if (ts.isNumericLiteral(node)) return Number(node.text);
  throw new Error('The package definition must contain only literal objects, arrays, booleans, numbers and strings.');
}

export function build(file, output) {
  const filename = resolve(file);
  if (!['.ts','.js'].includes(extname(filename)) || filename.endsWith('.d.ts')) throw new Error('Expected a .ts or .js entry.');
  const source = readFileSync(filename, 'utf8');
  if (Buffer.byteLength(source)>1_000_000) throw new Error('Source exceeds 1 MB.');
  const program = ts.createProgram([filename,resolve(here,'theme.d.ts')], config);
  const diagnostics = ts.getPreEmitDiagnostics(program);
  if (diagnostics.length) throw new Error(ts.formatDiagnostics(diagnostics, {
    getCurrentDirectory:()=>here, getCanonicalFileName:v=>v, getNewLine:()=>'\n'
  }));
  const tree = program.getSourceFile(filename);
  let definition, statement, mount = false;
  const exported = node => Boolean(node.modifiers?.some(m=>m.kind===ts.SyntaxKind.ExportKeyword));
  for (const node of tree.statements) {
    if (ts.isImportDeclaration(node)||ts.isImportEqualsDeclaration(node)||ts.isExportDeclaration(node)) {
      throw new Error('The v1 browser entry must be self-contained.');
    }
    if (ts.isVariableStatement(node)&&exported(node)) {
      const [d]=node.declarationList.declarations;
      if(d.name.getText()==='theme') {
        if (node.declarationList.declarations.length!==1 || !(node.declarationList.flags & ts.NodeFlags.Const)) throw new Error('Use export const theme.');
        definition=literal(d.initializer);
        statement=node;
      }
    }
    if (ts.isFunctionDeclaration(node)&&exported(node)&&node.name?.text==='mount'&&node.body) mount=true;
  }
  if (!definition || definition.apiVersion!==1 || !definition.templates?.index || !mount) throw new Error('Export a v1 theme definition and a mount function.');
  if (Object.hasOwn(definition,'script')) throw new Error('The script field is reserved for the builder.');
  const r=ts.transpileModule(source.slice(0,statement.getFullStart())+'\n'+source.slice(statement.end),{
    fileName:basename(filename),compilerOptions:{...config,noEmit:false}
  });
  const result=JSON.stringify({...definition,script:r.outputText},null,2)+'\n';
  if(Buffer.byteLength(result)>1_048_576) throw new Error('Package exceeds 1 MiB.');
  if(output) {
    const target=resolve(output);
    if(!target.endsWith('.wpr.json')) throw new Error('Output must end with .wpr.json');
    mkdirSync(dirname(target),{recursive:true});
    writeFileSync(target,result,'utf8');
  }
  return result;
}

if (process.argv[1] && resolve(process.argv[1])===fileURLToPath(import.meta.url)) {
  const args=process.argv.slice(2);
  if(args.length===2) build(args[0],args[1]);
  else if(args.length===0) {
    for(const name of ['fieldnotes.ts','afterhours.js']) build(resolve(here,'examples',name),resolve(here,'dist',name.split('.')[0]+'.wpr.json'));
  } else throw new Error('Usage: node build.mjs [source.ts output.wpr.json]');
}
