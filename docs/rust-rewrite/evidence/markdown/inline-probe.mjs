import fs from 'node:fs';
import { fromMarkdown } from 'mdast-util-from-markdown';
import { gfmFromMarkdown } from 'mdast-util-gfm';
import { gfm } from 'micromark-extension-gfm';
import MarkdownIt from 'markdown-it';
const fixtures=JSON.parse(fs.readFileSync('swift-fixtures.json','utf8'));
const options={extensions:[gfm()],mdastExtensions:[gfmFromMarkdown()]};
const it=new MarkdownIt({html:false,linkify:true,breaks:true});
const visit=(root,cb,key='children')=>{cb(root);for(const n of root[key]??[])visit(n,cb,key);};
for(const r of fixtures.filter(r=>r.test.startsWith('adversarial/') || r.test==='testTableCellsUseInlineFormattingAndOnlySafeLinks')){
  const mdast={htmlNodes:0,urls:[],images:[],code:[]}, tokens={htmlNodes:0, urls:[],images:[],code:[]};
  visit(fromMarkdown(r.source,options), n=>{
    if(n.type==='link')mdast.urls.push(n.url);
    if(n.type==='image')mdast.images.push(n.url);
    if(n.type==='html')mdast.htmlNodes++;
    if(n.type==='inlineCode')mdast.code.push(n.value);
  });
  for(const line of it.parse(r.source,{})) visit(line,n=>{
    if(n.type==='link_open')tokens.urls.push(n.attrGet('href'));
    if(n.type==='image')tokens.images.push(n.attrGet('src'));
    if(n.type.startsWith('html_'))tokens.htmlNodes++;
    if(n.type==='code_inline')tokens.code.push(n.content);
  });
  console.log(JSON.stringify({test:r.test, swiftLinks:r.links, swiftImages:r.imageURLs, mdast,tokens}));
}
const s='한😀 **기억**\r\n다음';
visit(fromMarkdown(s,options),n=>{if(n.type==='strong')console.log(JSON.stringify({probe:'strong',offsets:[n.position.start.offset,n.position.end.offset],utf8:[Buffer.byteLength(s.slice(0,n.position.start.offset)),Buffer.byteLength(s.slice(0,n.position.end.offset))]}));});
