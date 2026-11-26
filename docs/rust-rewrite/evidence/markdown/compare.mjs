import fs from 'node:fs';
import { performance } from 'node:perf_hooks';
import { fromMarkdown } from 'mdast-util-from-markdown';
import { gfmFromMarkdown } from 'mdast-util-gfm';
import { gfm } from 'micromark-extension-gfm';
import { unified } from 'unified';
import remarkParse from 'remark-parse';
import remarkGfm from 'remark-gfm';
import MarkdownIt from 'markdown-it';
import taskLists from 'markdown-it-task-lists';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const direct = s => fromMarkdown(s, { extensions: [gfmSyntax], mdastExtensions: [gfmTree] });
const [gfmSyntax, gfmTree] = [gfm(), gfmFromMarkdown()];
const processor = unified().use(remarkParse).use(remarkGfm).freeze();
const remark = s => processor.parse(s);
const it = new MarkdownIt({ html: false, linkify: true, breaks: true }).use(taskLists);
const itRaw = s => it.parse(s, {});
const alignment = a => a === 'right' ? 'trailing' : a === 'center' ? 'center' : 'leading';
const mdast = root => root.children.flatMap(n => {
  switch(n.type) {
    case 'heading': return [['heading',n.depth]];
    case 'paragraph': return [['paragraph']];
    case 'blockquote': return [['quote']];
    case 'code': return [['code']];
    case 'thematicBreak': return [['divider']];
    case 'html': return [['html']];
    case 'table': return [['table',n.align.length,n.align.map(alignment),n.children.length-1]];
    case 'list': return [['list',n.start ?? null,n.children.map(i => [i.checked ?? null,mdast(i)])]];
    case 'definition': case 'footnoteDefinition': return [];
    default: return [[n.type]];
  }
});
const itTree = tokens => {
  const root={children:[]}; const stack=[root];
  for (const token of tokens) {
    if(token.nesting === -1) { stack.pop(); continue; }
    const node={ token,children:[] }; stack.at(-1).children.push(node);
    if(token.nesting === 1) stack.push(node);
  }
  return root;
};
const itShape = root => root.children.map(n => {
  const t=n.token;
  switch(t.type) {
    case 'heading_open': return ['heading',Number(t.tag.slice(1))];
    case 'paragraph_open': return ['paragraph'];
    case 'blockquote_open': return ['quote'];
    case 'fence': case 'code_block': return ['code'];
    case 'hr': return ['divider'];
    case 'table_open': {
      const headings=n.children.find(x=>x.token.type==='thead_open').children[0].children;
      return ['table',headings.length,headings.map(c=>alignment(c.token.attrGet('style')?.split(':').at(-1))),n.children.find(x=>x.token.type==='tbody_open')?.children.length ?? 0];
    }
    case 'bullet_list_open': case 'ordered_list_open':
      return ['list',t.type==='ordered_list_open' ? Number(t.attrGet('start') ?? 1) : null,n.children.map(i=>{
        const checkbox=i.children[0]?.children[0]?.token.children?.[0];
        const state=checkbox?.type === 'html_inline' && checkbox.content.includes('task-list-item-checkbox') ? /\bchecked\b/.test(checkbox.content) : null;
        return [state,itShape(i)];
      })];
    default: return [t.type];
  }
});
const parsers={ 'micromark/mdast': [direct,mdast], 'remark/GFM': [remark,mdast], 'markdown-it': [itRaw,x=>itShape(itTree(x))] };
for (const opt of ['markdown-rs','comrak','pulldown-cmark']) {
  const modulePath=`./wasm-out/${opt}/spike.js`;
  const { shape }=require(modulePath);
  if (typeof shape !== 'function') throw new Error(`${opt}: WASM adapter must export shape`);
  parsers[opt]=[shape,JSON.parse];
}
const swift = s => s.map(n => {
  const [[kind,value]]=Object.entries(n);
  if(kind==='heading') return [kind,value._0];
  if(kind==='table') return [kind,value._0,value._1,value._2];
  if(kind==='list') return [kind,value._0 ?? null,value._1.map(i => [i.checked ?? null,swift(i.blocks)])];
  return [kind];
});
const rows=JSON.parse(fs.readFileSync('swift-fixtures.json','utf8')).map(r=>({ ...r,swift:swift(r.blocks),candidates:Object.fromEntries(Object.entries(parsers).map(([k,[parse,shape]])=>[k,shape(parse(r.source))])) }));
fs.writeFileSync('comparison.json', JSON.stringify(rows,null,2)+'\n');
const sameShape = (row, candidate) => JSON.stringify(row.swift) === JSON.stringify(row.candidates[candidate]);
const isAdversarial = row => row.test.startsWith('adversarial/');
const candidates = Object.keys(parsers);
const xctestRows = rows.filter(row => !isAdversarial(row));
const adversarialRows = rows.filter(isAdversarial);
const differing = rows.map((row, index) => ({ row, id: index + 1 }))
  .filter(({ row }) => candidates.some(candidate => !sameShape(row, candidate)));
const bySource = new Map();
for (const { row, id } of differing) {
  const ids = bySource.get(row.source) ?? [];
  ids.push(id);
  bySource.set(row.source, ids);
}
console.log(JSON.stringify({
  fixtureRows: rows.length,
  xctestMethods: new Set(xctestRows.map(row => row.test)).size,
  agreements: Object.fromEntries(candidates.map(candidate => [candidate, {
    swift: xctestRows.filter(row => sameShape(row, candidate)).length,
    adversarial: adversarialRows.filter(row => sameShape(row, candidate)).length,
  }])),
  mismatches: {
    xctest: differing.filter(({ row }) => !isAdversarial(row)).length,
    adversarial: differing.filter(({ row }) => isAdversarial(row)).length,
    allCases: differing.length,
    distinctSources: bySource.size,
    duplicateSourceCaseIds: [...bySource.values()].filter(ids => ids.length > 1),
  },
}, null, 2));
const source=fs.readFileSync('long.md','utf8');
const N=50, WARMUP=15, samples={};
for(const [name,[parse]] of Object.entries(parsers)) {
  for(let i=0;i<WARMUP;i++) parse(source);
  samples[name]=[];
}
for(let i=0;i<N;i++) {
  const names=Object.keys(parsers), rotated=names.slice(i%names.length).concat(names.slice(0,i%names.length));
  for (const name of rotated) {
    const [parse]=parsers[name]; const start=performance.now(); const parsed=parse(source);
    samples[name].push(performance.now()-start);
    if(!parsed) throw Error('no parse');
  }
}
const sorted=s=>[...s].sort((a,b)=>a-b);
const rank=(s,p)=>sorted(s)[Math.ceil(s.length*p)-1];
console.log(JSON.stringify({bytes:Buffer.byteLength(source),lines:(source.match(/\n/g)||[]).length,iterations:N,warmup:WARMUP,stats:Object.fromEntries(Object.entries(samples).map(([k,s])=>[k,{median:(sorted(s)[N/2-1]+sorted(s)[N/2])/2,p95:rank(s,.95)}])),samples},null,2));
