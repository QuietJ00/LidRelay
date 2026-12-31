'use strict';
const root=document.getElementById('answer');
const send=(type,value)=>window.webkit.messageHandlers.answer.postMessage({type,value});
const scripts=new Map();
function use(file){
  if(!scripts.has(file)) scripts.set(file,new Promise((resolve,reject)=>{
    const tag=document.createElement('script');
    tag.src=file+'.js';tag.onload=resolve;tag.onerror=reject;document.head.append(tag);
  }));
  return scripts.get(file);
}
function el(name,cls='',text=''){
  const e=document.createElement(name);e.className=cls;e.textContent=text;return e;
}
function button(title,action){
  const b=el('button','',title);
  b.onclick=e=>{if(e.isTrusted)action(b)};return b;
}
function copy(read,title="복사"){
  return button(title,b=>{send('copy',read());b.textContent='복사됨';setTimeout(()=>b.textContent=title,1250)});
}
function polishEmphasis(){
  const walker=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);
  const nodes=[];
  while(walker.nextNode()){
    const n=walker.currentNode;
    if(!n.parentElement.closest('code,pre,.math-slot') && n.data.includes('**'))nodes.push(n);
  }
  for(const node of nodes) {
    const bits=node.data.split(/\*\*([^*\n]+?)\*\*/g);
    if(bits.length>1)node.replaceWith(...bits.map((part,i)=>i%2?el('strong','',part):document.createTextNode(part)));
  }
}
function clean(source){
  const text=source.replace(/!\[([^\]\n]*)\]\((https?:\/\/[^)\s]+)\)/g,(_,title,url)=>'['+(title||'이미지')+' ↗]('+url+')').replace(/\[([^\]\n]+)\]\(\[(https?:\/\/[^\]\s]+)\]\(\2\)\)/g,'[$1]($2)');
  // A pasted transcript can escape every Markdown delimiter and put blank lines between rows.
  return text.replace(/^(?:[ \t]*\\?\|[^\n]*\|[ \t]*(?:\r?\n|$)(?:[ \t]*\r?\n)*){2,}/gm,block=>{
    if(!/^\s*\\?\|\s*:?-{3,}/m.test(block))return block;
    const lines=block.trim().split(/\r?\n/).filter(l=>l.trim());
    return lines.map(l=>l.replace(/^(\s*)\\\|/,'$1|').replace(/\\([*\x60])/g,'$1')).join('\n')+'\n\n';
  });
}
function markdown(source,math){
  if(/^\s*(?:<!doctype\s+html|<html[\s>]|<svg[\s>])/i.test(source)){
    const pre=el('pre'),code=el('code',/^\s*<svg/i.test(source)?'language-svg':'language-html',source);
    pre.append(code);return pre.outerHTML;
  }
  const md=new marked.Marked({gfm:true,breaks:true});
  md.use({extensions:[{
    // Markdown does not close "**" between a bracket and a Korean particle, as in **3개(약)**입니다.
    name:'strongBeside',level:'inline',
    start(s){return s.indexOf('**')},
    tokenizer(s){
      const m=/^\*\*(?![\s*])((?:`[^`\n]*`|(?!\*\*)[^\n`])+?)\*\*(?!\*)/.exec(s);
      if(!m||/\s$/.test(m[1])||!/^[\p{P}\p{S}]|[\p{P}\p{S}]$/u.test(m[1]))return;
      return {type:'strong',raw:m[0],text:m[1],tokens:this.lexer.inlineTokens(m[1])};
    }
  },{
    name:'displayFormula',level:'block',
    start(s){return s.search(/(?:^|\n)(?:\$\$|\\\[)/)},
    tokenizer(s){
      const m=/^(?:\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\])[ \t]*(?:\n|$)/.exec(s);
      if(!m)return;
      const index=math.push({text:m[1]||m[2],display:true,raw:m[0]})-1;
      return {type:'displayFormula',raw:m[0],index};
    },
    renderer(t){return '<span class="math-slot" data-formula="'+t.index+'"></span>'}
  },{
    name:'formula',level:'inline',
    start(s){return s.search(/\\[\[(]|\$/)},
    tokenizer(s){
      const m=/^(?:\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\]|\\\((.+?)\\\)|\$(?!\s)([^$\n]*?\S)\$(?!\d))/.exec(s);
      if(!m)return;
      const index=math.push({text:m[1]||m[2]||m[3]||m[4],display:!!(m[1]||m[2]),raw:m[0]})-1;
      return {type:'formula',raw:m[0],index};
    },
    renderer(t){return '<span class="math-slot" data-formula="'+t.index+'"></span>'}
  }]});
  return DOMPurify.sanitize(md.parse(clean(source)),{
    ALLOWED_TAGS:'p ul ol li h1 h2 h3 h4 h5 h6 table thead tbody tr th td strong em del s b i br hr a code pre blockquote details summary input sup sub kbd mark span'.split(' '),
    ALLOWED_ATTR:['href','title','class','data-formula','align','type','checked','disabled','open','start'],
    ALLOW_DATA_ATTR:false,ALLOW_ARIA_ATTR:false
  });
}
function enhanceTable(table){
  const fig=el('figure'),wrap=el('div','scroll'),bar=el('div','tablebar');
  const data=()=>[...table.rows].map(r=>[...r.cells].map(c=>(c.querySelector('.sort')?c.innerText.slice(0,-2):c.innerText).replace(/[\t\n]+/g,' ')).join('\t')).join('\n');
  const b=copy(data,'표 복사');b.title='탭으로 구분해 복사';bar.append(b);
  table.replaceWith(fig);fig.append(bar,wrap);wrap.append(table);
  const body=table.tBodies[0];if(!body)return;
  for(const cell of table.querySelectorAll('td')) {
    const n=cell.textContent.length;cell.className=n>76?'long':n>20?'mid':'';
  }
  [...table.querySelectorAll('th')].forEach((th,i)=>{
    th.title='클릭하여 정렬';th.tabIndex=0;
    th.onclick=()=>{
      const asc=th.getAttribute('aria-sort')!=='ascending';
      table.querySelectorAll('th').forEach(h=>{h.removeAttribute('aria-sort');h.querySelector('.sort')?.remove()});
      th.setAttribute('aria-sort',asc?'ascending':'descending');th.append(el('span','sort',asc?' ↑':' ↓'));
      const collator=new Intl.Collator('ko',{numeric:true});
      const cells=r=>r.cells[i]?.textContent.trim()||'';
      [...body.rows].sort((a,b)=>{
        const fa=Number(cells(a).replaceAll('−','-')),fb=Number(cells(b).replaceAll('−','-'));
        return (asc?1:-1)*(Number.isFinite(fa)&&Number.isFinite(fb)?fa-fb:collator.compare(cells(a),cells(b)));
      }).forEach(r=>body.append(r));
    };
    th.onkeydown=e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();th.click()}};
  });
}
function delimited(text,sep){
  const rows=[];let row=[],part='',quoted=false;
  for(let i=0;i<text.length;i++){
    const c=text[i];
    if(c==='"'){
      if(quoted&&text[i+1]==='"'){part+='"';i++}else quoted=!quoted;
    }else if(!quoted&&c===sep){row.push(part);part=''}
    else if(!quoted&&c==='\n'){row.push(part);rows.push(row);part='';row=[]}
    else if(c!=='\r')part+=c;
  }
  if(part||row.length)rows.push([...row,part]);
  if(quoted||rows.length<2||rows.length>500||rows[0].length>32||rows.some(r=>r.length!==rows[0].length))return;
  const table=el('table'),head=table.createTHead(),body=table.createTBody();
  rows.forEach((fields,i)=>{
    const tr=(i?body:head).insertRow();
    for(const value of fields)tr.append(el(i?'td':'th','',value));
  });
  return table;
}

async function enhanceCode(pre,index){
  const code=pre.querySelector('code');if(!code)return;
  const text=code.textContent,lang=(code.className.match(/language-([\w+-]+)/)?.[1]||'').toLowerCase();
  const panel=el('section'),bar=el('header');pre.replaceWith(panel);panel.append(bar,pre);
  bar.append(el('span','',lang||'코드'),button('줄바꿈',()=>pre.classList.toggle('wrap')),copy(()=>text));
  if(lang==='csv'||lang==='tsv'){
    const table=delimited(text,lang==='csv'?',':'\t');
    if(table){
      panel.append(table);enhanceTable(table);pre.hidden=true;
      bar.append(button('원문',b=>{pre.hidden=!pre.hidden;table.closest('figure').hidden=!pre.hidden;b.textContent=pre.hidden?'원문':'표'}));
      return;
    }
  }
  if(['html','htm','svg'].includes(lang))bar.append(button('미리보기',()=>send('preview',text)));
  if(['mermaid','chart','chartjs','latex','math','tex'].includes(lang)&&text.length<24000) {
    const area=el('div','visual');panel.append(area);
    try {
      if(lang==='mermaid'){
        if(/%%\{|^\s*---|\bclick\s/i.test(text))throw Error();
        await use('mermaid.min');
        mermaid.initialize({startOnLoad:false,securityLevel:'strict',theme:matchMedia('(prefers-color-scheme:dark)').matches?'dark':'neutral',flowchart:{htmlLabels:false},suppressErrorRendering:true});
        const {svg}=await mermaid.render('diagram'+index,text);
        area.innerHTML=DOMPurify.sanitize(svg,{USE_PROFILES:{svg:true,svgFilters:true},FORBID_TAGS:['a','foreignObject','script']});
      } else if(lang.startsWith('chart')){
        const spec=JSON.parse(text,(k,v)=>{if(['__proto__','constructor','prototype'].includes(k))throw Error();return v});
        if(!['line','bar','pie','doughnut','radar','scatter'].includes(spec.type)||!Array.isArray(spec.data?.datasets))throw Error();
        await use('chart.umd.min');const canvas=el('canvas');area.append(canvas);
        new Chart(canvas,{type:spec.type,data:spec.data,options:{animation:false,responsive:true,color:matchMedia('(prefers-color-scheme:dark)').matches?'#ddd':'#555'}});
      } else {
        await use('katex.min');katex.render(text,area,{displayMode:true,trust:false,maxExpand:500,maxSize:12});
      }
      pre.hidden=true;
      bar.append(button('원문',b=>{pre.hidden=!pre.hidden;area.hidden=!pre.hidden;b.textContent=pre.hidden?'원문':'결과'}));
    }catch{area.remove()}
  }else if(lang&&text.length<48000){
    await use('highlight.min');if(hljs.getLanguage(lang))hljs.highlightElement(code);
  }
}
let lastHeight=0,drawing=false;
function measure(){
  // While formulas and code are still being drawn, the height is not the final one.
  if(!root.hasChildNodes()||(drawing&&lastHeight))return;
  const height=Math.ceil(root.getBoundingClientRect().height);
  if(height!==lastHeight&&height>0){lastHeight=height;send('height',height)}
}
new ResizeObserver(measure).observe(root);
async function renderAnswer(source){
  const math=[];
  drawing=true;
  try {
    if(window.Chart) root.querySelectorAll('canvas').forEach(c=>window.Chart.getChart(c)?.destroy());
    root.innerHTML=markdown(source,math);
    polishEmphasis();
    for(const node of root.querySelectorAll('input')){
      if(node.type!=='checkbox')node.remove();else node.disabled=true;
    }
    for(const a of root.querySelectorAll('a')){
      const href=a.getAttribute('href')||'';
      if(!/^https?:\/\//i.test(href))a.removeAttribute('href');
      else { a.title=href;a.onclick=e=>{e.preventDefault();if(e.isTrusted)send('link',href)} }
    }
    root.querySelectorAll('table').forEach(enhanceTable);
    if(math.length){
      await use('katex.min');
      for(const node of root.querySelectorAll('.math-slot')){
        const f=math[Number(node.dataset.formula)];if(!f)continue;
        try{katex.render(f.text,node,{displayMode:f.display,trust:false,maxExpand:500,maxSize:12})}catch{node.textContent=f.raw}
      }
    }
    await Promise.allSettled([...root.querySelectorAll('pre')].map(enhanceCode));
    if(!root.textContent.trim()&&!root.querySelector('canvas,svg'))throw Error('empty');
  }catch{root.innerText=source}
  drawing=false;measure();return true;
}
