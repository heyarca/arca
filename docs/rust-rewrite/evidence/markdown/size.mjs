import { build } from 'esbuild';
import { gzipSync } from 'node:zlib';
const entries={
  mdast: `import { fromMarkdown } from 'mdast-util-from-markdown'; import {gfm} from 'micromark-extension-gfm'; import {gfmFromMarkdown} from 'mdast-util-gfm'; const options={extensions:[gfm()],mdastExtensions:[gfmFromMarkdown()]}; export const parse=s=>fromMarkdown(s,options);`,
  remark: `export {default as Markdown} from 'react-markdown';export {default as remarkGfm} from 'remark-gfm';`,
  markdownIt: `import MarkdownIt from 'markdown-it';import taskLists from 'markdown-it-task-lists';const instance=new MarkdownIt({html:false,linkify:true,breaks:true}).use(taskLists);export const parse=s=>instance.parse(s,{});`,
  shikiJsTs: `import {createHighlighterCore} from 'shiki/core';import {createJavaScriptRegexEngine} from 'shiki/engine/javascript';import ts from 'shiki/langs/typescript.mjs';import js from 'shiki/langs/javascript.mjs';import dark from 'shiki/themes/github-dark.mjs';export const create=()=>createHighlighterCore({engine:createJavaScriptRegexEngine(),themes:[dark],langs:[ts,js]});`,
};
for(const [name,contents] of Object.entries(entries)) {
  const {outputFiles:[f]}=await build({stdin:{contents,resolveDir:process.cwd()},outfile:`out/${name}.js`,bundle:true,minify:true,target:'safari17',platform:'browser',format:'esm',external:['react','react/jsx-runtime'],write:false});
  console.log(`${name}\t${f.contents.byteLength}\t${gzipSync(f.contents,{level:9}).byteLength}`);
}
