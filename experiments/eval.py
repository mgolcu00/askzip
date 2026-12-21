import json,re,math,time,numpy as np
from collections import Counter,defaultdict
ch=json.load(open('chunks.json'));q=json.load(open('queries.json'))
D=np.fromfile('chunks.f32','f4').reshape(len(ch),-1);Q=np.fromfile('queries.f32','f4').reshape(len(q),-1)
sec=np.array([c[0] for c in ch])
def rep(name,S):
    r={1:0,5:0,10:0}
    for i,(s,_) in enumerate(q):
        order=[];
        for j in np.argsort(-S[i])[:80]:
            if sec[j] not in order: order.append(sec[j])
        for k in r: r[k]+= s in order[:k]
    print(f'{name:26s}',{k:round(100*v/len(q),1) for k,v in r.items()})
mu=D.mean(0);A=D-mu;B=Q-mu
n=lambda x:x/np.linalg.norm(x,axis=1,keepdims=True)
vf=n(B)@n(A).T;rep('vektor float32',vf)
vb=np.sign(B)@np.sign(A).T;rep('vektor 1 bit (64 B)',vb)
tok=lambda s:re.findall(r'[a-z0-9_]+',s.lower())
df=Counter();tf=[]
for _,c in ch: t=Counter(tok(c));tf.append(t);df.update(t.keys())
N=len(ch);L=np.array([sum(t.values()) for t in tf]);avg=L.mean();post=defaultdict(list)
for j,t in enumerate(tf):
    for w,f in t.items(): post[w].append((j,f))
bm=np.zeros((len(q),N))
for i,(_,s) in enumerate(q):
    for w in tok(s):
        idf=math.log(1+(N-df[w]+.5)/(df[w]+.5))
        for j,f in post[w]: bm[i,j]+=idf*f*2.2/(f+1.2*(.25+.75*L[j]/avg))
rep('BM25 (kelime)',bm)
def rank(S): return np.argsort(np.argsort(-S,axis=1),axis=1)
rep('BM25 + 1 bit (RRF)',1/(60+rank(bm))+1/(60+rank(vb)))
bits=np.packbits(A>0,axis=1);qb=np.packbits(B>0,axis=1);open('index.bin','wb').write(bits.tobytes())
t=time.time()
for i in range(100): np.bitwise_count(bits^qb[i]).sum(1).argmin()
print('indeks',bits.nbytes,'tarama ms',(time.time()-t)*10)
# kelime indeksi: fark + varint
def vi(x): return max(1,(x.bit_length()+6)//7)
sz=sum(len(w)+2 for w in post)+sum(sum(vi(a-b) for (a,_),b in zip(p,[0]+[x for x,_ in p]))+len(p)//2 for p in post.values());print('kelime indeksi tahmini',sz)
