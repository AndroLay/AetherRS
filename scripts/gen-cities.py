# Build data/cities.txt from GeoNames (CC BY 4.0). Arguments: data folder, output file.
import sys,zipfile,ctypes,collections
D,OUT=sys.argv[1],sys.argv[2]
icu=ctypes.WinDLL('icu.dll')
EXTRA={'Asia/Urumqi':'Central Asia Standard Time','America/Coyhaique':'Magallanes Standard Time','America/Ciudad_Juarez':'Mountain Standard Time'}
def win(iana):
    b=ctypes.create_unicode_buffer(128); e=ctypes.c_int(0)
    icu.ucal_getWindowsTimeZoneID(ctypes.c_wchar_p(iana),-1,b,128,ctypes.byref(e))
    return EXTRA.get(iana) or (b.value if e.value<=0 else '')
ctry={}
for l in open(D+'/countryInfo.txt',encoding='utf-8'):
    if not l.startswith('#'):
        p=l.split('\t'); ctry[p[0]]=p[4]
adm={}
for l in open(D+'/admin1CodesASCII.txt',encoding='utf-8'):
    p=l.rstrip('\n').split('\t'); adm[p[0]]=p[1]
rows=[]; bad=collections.Counter()
with zipfile.ZipFile(D+'/cities5000.zip') as z:
    for l in z.read('cities5000.txt').decode('utf-8').split('\n'):
        p=l.split('\t')
        if len(p)<19: continue
        name,asc,lat,lon,code,cc,a1,pop,tz=p[1],p[2],float(p[4]),float(p[5]),p[7],p[8],p[10],int(p[14] or 0),p[17]
        if code in('PPLX','PPLH','PPLQ','PPLW'): continue   # parts of cities, abandoned places
        if pop<(5000 if cc=='ID' else 15000) and code!='PPLC': continue
        w=win(tz)
        if not w: bad[tz]+=1; continue
        reg=adm.get(cc+'.'+a1,''); c=ctry.get(cc,cc)
        place=c if not reg or reg==name or reg==c else reg+', '+c
        rows.append((-pop,name,asc if asc!=name else '',place,w,lat,lon))
rows.sort(key=lambda r:(r[0],r[1]))
seen=set(); out=[]
zs=[];rs=[];zi={};ri={}
for _,n,a,r,w,la,lo in rows:
    if any(ch in n+r for ch in '|\n') or (n,r) in seen: continue
    seen.add((n,r))
    if w not in zi: zi[w]=len(zs); zs.append(w)
    if r not in ri: ri[r]=len(rs); rs.append(r)
    out.append(f'{n}|{ri[r]}|{zi[w]}|{la:.2f}|{lo:.2f}')
with open(OUT,'w',encoding='utf-8',newline='\n') as f:
    f.write('# Places from GeoNames (https://www.geonames.org), CC BY 4.0. Largest first.\n')
    f.write('#zones\n'+'\n'.join(zs)+'\n#regions\n'+'\n'.join(rs)+'\n#cities\n'+'\n'.join(out)+'\n')
print(len(out),'cities',len(zs),'zones',len(rs),'regions',bad.most_common(5))
