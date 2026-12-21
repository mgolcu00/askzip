import os,re,json,random,html
from html.parser import HTMLParser
root=os.environ['DOC']; secs=[]
class P(HTMLParser):
    def __init__(s): super().__init__(); s.h=None; s.buf=[]; s.title=''; s.skip=0; s.out=[]; s.on=False
    def flush(s):
        t=re.sub(r'[ \t]+',' ',''.join(s.buf)); t=re.sub(r'\n\s*\n+','\n',t).strip()
        if s.title and len(t)>250: s.out.append((s.title,t))
        s.buf=[]
    def handle_starttag(s,t,a):
        if t=='main': s.on=True
        if t in('script','style','nav','button'): s.skip+=1
        if t in('h1','h2','h3','h4') and s.on: s.flush(); s.h=''
    def handle_endtag(s,t):
        if t=='main': s.flush(); s.on=False
        if t in('script','style','nav','button'): s.skip=max(0,s.skip-1)
        if t in('h1','h2','h3','h4') and s.h is not None: s.title=re.sub(r'\s+',' ',s.h).strip(' §'); s.h=None
        if t in('p','li','pre','div','tr'): s.buf.append('\n')
    def handle_data(s,d):
        if s.skip or not s.on: return
        if s.h is not None: s.h+=d
        else: s.buf.append(d)
books=['book','reference','nomicon','cargo','rustc','rustdoc','edition-guide','embedded-book','rust-by-example','style-guide','error_codes','unstable-book','clippy']
seen=set()
for b in books:
    for dp,_,fs in sorted(os.walk(f'{root}/{b}')):
        for f in sorted(fs):
            if not f.endswith('.html') or f in('print.html','toc.html','404.html') or re.search(r'book/(first|second|2018)-edition',dp): continue
            p=P(); p.feed(open(f'{dp}/{f}',errors='ignore').read()); p.flush()
            for t,x in p.out:
                if x not in seen: seen.add(x); secs.append((b,t,x))
chunks=[]
for i,(b,t,x) in enumerate(secs):
    cur=''
    for line in x.split('\n'):
        while len(line)>900: chunks.append((i,cur+line[:900])); cur='';line=line[900:]
        if len(cur)+len(line)>900: chunks.append((i,cur)); cur=''
        cur+=line+'\n'
    if cur.strip(): chunks.append((i,cur))
from collections import Counter
tc=Counter(t.lower() for _,t,_ in secs); random.seed(7)
q=[(i,t) for i,(b,t,x) in enumerate(secs) if tc[t.lower()]==1 and 3<=len(t.split())<=12 and b!='error_codes']
random.shuffle(q); q=q[:400]
json.dump(chunks,open('chunks.json','w')); json.dump(q,open('queries.json','w'))
raw=''.join(c for _,c in chunks).encode(); open('raw.txt','wb').write(raw)
print(len(secs),'bolum',len(chunks),'parca',len(raw),'bayt',len(q),'soru'); print([t for _,t in q[:8]])
