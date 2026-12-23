"""The AetherRS logo and app icons, drawn as vector shapes. Original artwork.

Writes assets/logo/aetherrs.ico, aetherrs-<size>.png, assets/icons/*.ico, the vector sources assets/icons/svg/*.svg and
src/shell/start_mark.rs, the shapes of the Start button.

    python -m pip install pillow shapely
    python scripts/icons/make.py [--sheet sheet.png]

The pictures are rendered by Microsoft Edge without a window, so this runs on Windows only. The programs themselves only
use the finished .ico files; building AetherRS needs neither Python nor Edge.

One family: a rich solid layer, a pane of frosted glass in front of it, light from the top left, one warm accent. Every
icon has a second drawing for 16 to 24 pixels with fewer and thicker parts (`small=True`).

The logo is a kite that is the letter A: free and light. Its folded peak and its two legs are four panes, like a window.
"""
import io,math,os,struct,subprocess,sys,tempfile
from PIL import Image
from shapely.geometry import Polygon,LineString,box
from shapely.ops import unary_union
from shapely import affinity as af
ROOT=os.path.abspath(os.path.join(os.path.dirname(__file__),'..','..'))
EDGE=[os.path.join(os.environ.get(v,''),r'Microsoft\Edge\Application\msedge.exe') for v in ('ProgramFiles(x86)','ProgramFiles')]
SIZES=(16,20,24,32,40,48,64,96,256)
WARM=('#FFC46B','#FF7A8A')
class Icon:
    def __init__(s,name,small): s.n=name+('s' if small else ''); s.small=small; s.defs=[]; s.body=[]; s.c=0
    def id(s): s.c+=1; return f'{s.n}{s.c}'
    def grad(s,x1,y1,x2,y2,*st):
        i=s.id(); s.defs.append(f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">'+''.join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>' for o,c,a in st)+'</linearGradient>'); return f'url(#{i})'
    def g2(s,a,b,box=(20,20,236,236)): return s.grad(*box,(0,a,1),(1,b,1))
    def add(s,x): s.body.append(x); return x
    def warm(s,x1=90,y1=90,x2=170,y2=170): return s.grad(x1,y1,x2,y2,(0,WARM[0],1),(1,WARM[1],1))
    def shadow(s,shape,clip,dark,dy=7,o=.38):
        """soft contact shadow of `shape` that only falls on `clip`"""
        if s.small: return
        c,f=s.id(),s.id(); s.defs.append(f'<clipPath id="{c}">{clip}</clipPath><filter id="{f}" filterUnits="userSpaceOnUse" x="-40" y="-40" width="336" height="336"><feGaussianBlur stdDeviation="8"/></filter>')
        s.add(f'<g clip-path="url(#{c})"><g filter="url(#{f})" transform="translate(0 {dy})" fill="{dark}" opacity="{o}">{shape}</g></g>')
    def glass(s,shape,behind,tint=('#FFFFFF',.86,'#E6EEFF',.50),box=(60,60,220,230),dark='#101840',edge=.85,body=None):
        """body=(light, deep, rim): the pane also stands on its own, so it has a colour and an edge on any background"""
        if s.small:
            s.add(f'<g fill="{s.grad(*box,(0,"#FFFFFF",1),(1,body[1] if body else tint[2],1))}">{shape}</g>')
            if body: s.add(f'<g fill="none" stroke="{body[2]}" stroke-opacity=".55" stroke-width="7">{shape}</g>')
            return
        s.shadow(shape,behind,dark)
        c,f=s.id(),s.id(); s.defs.append(f'<clipPath id="{c}">{shape}</clipPath><filter id="{f}" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="11"/></filter>')
        if body: s.add(f'<g fill="{s.grad(*box,(0,body[0],1),(1,body[1],1))}">{shape}</g>')
        s.add(f'<g clip-path="url(#{c})"><g filter="url(#{f})">{"".join(s.solid)}</g></g>')
        s.add(f'<g fill="{s.grad(*box,(0,tint[0],tint[1]),(1,tint[2],tint[3]))}">{shape}</g>')
        s.add(f'<g fill="none" stroke="{s.grad(*box,(0,"#FFFFFF",edge),(.5,"#FFFFFF",.15),(1,"#FFFFFF",.45))}" stroke-width="3">{shape}</g>')
        if body: s.add(f'<g fill="none" stroke="{s.grad(*box,(0,body[2],.10),(1,body[2],.55))}" stroke-width="3">{shape}</g>')
    def base(s,x): s.solid=getattr(s,'solid',[])+[x]; s.add(x)
    def svg(s): return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="100%" height="100%"><defs>{"".join(s.defs)}</defs>{"".join(s.body)}</svg>'
def rr(x,y,w,h,r,t=''): return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" {t}/>'
def ci(x,y,r,t=''): return f'<circle cx="{x}" cy="{y}" r="{r}" {t}/>'
def pa(d,t=''): return f'<path d="{d}" {t}/>'
def ln(d,w,c,o=1): return f'<path d="{d}" fill="none" stroke="{c}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round" opacity="{o}"/>'


# ---- shapes with soft corners
def quad(a,c,b,n=24): return [((1-t)**2*a[0]+2*t*(1-t)*c[0]+t*t*b[0],(1-t)**2*a[1]+2*t*(1-t)*c[1]+t*t*b[1]) for t in (i/n for i in range(n+1))]
def path(g):
    p=list(g.simplify(.06).exterior.coords)[:-1]; return 'M'+'L'.join(f'{x:.1f} {y:.1f}' for x,y in p)+'Z'
def big(g): return g if g.geom_type=='Polygon' else max(g.geoms,key=lambda q:q.area)
def ribbon(c,w0,w1):
    n=len(c); return unary_union([LineString([c[i],c[i+1]]).buffer(w0+(w1-w0)*i/(n-2),quad_segs=10) for i in range(n-1)])
C=dict(tl=('#D3C6FF','#8D66FF'),tr=('#86CFFF','#3B7BFF'),bl=('#7F52F7','#421CC2'),br=('#6DEBFB','#1E90ED'),rib=('#FF7886','#FFC96C'))
def mark_shapes(small,ang=10,cx=136,cy=108,W=80,T=-100,y=4,Wf=99,F=88,inner=33,k=7,kl=2,g=None,soft=None,r=13,sc=1.0,tail=True):
    g=g or (12.5 if not small else 19); soft=soft or (10 if not small else 8); far=300; h=g/2
    def e(a,b,k):
        L=math.dist(a,b); m=((a[0]+b[0])/2+(b[1]-a[1])/L*k*2,(a[1]+b[1])/2-(b[0]-a[0])/L*k*2); return quad(a,m,b)[:-1]
    sil=Polygon(e((0,T),(W,y),k)+e((W,y),(Wf,F),kl)+[(Wf,F)]+e((-Wf,F),(-W,y),kl)+e((-W,y),(0,T),k)).buffer(-r).buffer(r,quad_segs=20)
    op=Polygon([(-h,y),(h,y),(inner,F+60*(inner-h)/(F-y)*.0),(inner+6,F+30),(-inner-6,F+30),(-inner,F)])
    rnd=lambda q: big(q.buffer(-soft,quad_segs=16).buffer(soft,quad_segs=16))
    put=lambda q: af.translate(af.scale(af.rotate(q,ang,origin=(0,0)),sc,sc,origin=(0,0)),cx,cy)
    peak=rnd(sil.intersection(box(-far,-far,far,y-h))); low=sil.intersection(box(-far,y+h,far,far)).difference(op)
    legs=sorted([rnd(q) for q in low.geoms if q.area>200],key=lambda q:q.centroid.x)
    rib=None
    if tail:
        c=quad((1,F-32),(3,F+8),(-20,F+16),20)+quad((-20,F+16),(-42,F+23),(-60,F+46),20)[1:]; rib=big(ribbon(c,*((8.8,3.4) if not small else (12.5,6.5))))
    return dict(tl=put(peak),tr=put(peak.intersection(box(0,-far,far,far))),bl=put(legs[0]),br=put(legs[-1])),(put(rib) if rib else None)
def mark(small=False,mono=None,**k):
    s=Icon('mark',small); p,rib=mark_shapes(small,**k)
    if rib is not None: b=rib.bounds; s.add(pa(path(rib),f'fill="{mono or s.grad(b[2],b[1],b[0],b[3],(0,C["rib"][0],1),(1,C["rib"][1],1))}"'))
    for n in ('tl','tr','bl','br'):
        if mono and n=='tr': continue
        b=p[n].bounds; s.add(pa(path(p[n]),f'fill="{mono or s.grad(*b,(0,C[n][0],1),(1,C[n][1],1))}"'))
    return s

# ---- logo
def logo(small=False,mono=None):
    k=dict(W=74,Wf=92,T=-104,y=8,inner=31)
    # 16-24 px: larger, almost upright, a wide opening and no tail: the A comes first
    if small: k=dict(ang=6,cx=128,cy=132,W=82,Wf=104,T=-122,y=6,F=108,inner=34,g=24,soft=9,tail=False)
    return mark(small,mono,**k)

# ---- apps
BACK='M20 80 C20 62 32 50 50 50 L90 50 C100 50 107 53 113 59 L127 72 L206 72 C224 72 236 84 236 102 L236 184 C236 202 224 214 206 214 L50 214 C32 214 20 202 20 184Z'
def files(small=False):
    """a folder with three coloured tabs, like books on a shelf; they shine through the glass front"""
    s=Icon('files',small)
    s.base(pa(BACK,f'fill="{s.g2("#FFB02E","#DE6A00")}"'))
    for x,y,a,b in ((40,76,'#FF7C98','#EE3A6C'),(98,60,'#9A84FF','#5632E4'),(156,84,'#5CCBFF','#1F6DEE')):
        s.base(rr(x,y-(6 if small else 0),58,90,15,f'fill="{s.grad(x,y,x+50,y+80,(0,a,1),(1,b,1))}"'))
    f=rr(20,112,216,104,28)
    if small: s.add(rr(20,112,216,104,28,f'fill="{s.grad(20,112,20,216,(0,"#FFE79E",1),(1,"#FFBE38",1))}"'))
    else: s.glass(f,pa(BACK),('#FFF0BE',.78,'#FFC440',.88),(20,112,236,216),'#6A2A00',body=('#FFE39A','#FFB52E','#C46A00'))
    return s
def notepad(small=False):
    s=Icon('note',small)
    s.base(rr(30,18,158,196,32,f'fill="{s.g2("#4FB2FF","#1746D8")}"'))
    p=rr(64,46,164,194,30); s.glass(p,rr(30,18,158,196,32),('#FFFFFF',.90,'#D6E4FF',.62),body=('#FFFFFF','#A9C6FF','#2458D8'))
    b='#2B5FE3'
    if small: s.add(ln('M100 100H192',22,b)+ln('M100 146H192',22,b)+ln('M100 192H146',22,'#FF7A6B'))
    else: s.add(ln('M96 96H196',13,b,.95)+ln('M96 130H196',13,b,.6)+ln('M96 164H172',13,b,.6)+ln('M96 200H134',13,s.warm(90,194,140,206)))
    return s
def calc(small=False):
    s=Icon('calc',small)
    s.base(rr(38,16,180,224,40,f'fill="{s.g2("#7C86FF","#3421B8")}"'))
    s.add(rr(62,40,132,54,16,f'fill="#FFFFFF" fill-opacity="{.96 if small else .92}"'))
    if small:
        for x in (62,136): s.add(rr(x,114,58,46,12,'fill="#D9DCFF"'))
        s.add(rr(62,174,58,46,12,'fill="#D9DCFF"')+rr(136,174,58,46,12,'fill="#FF8A6E"')); return s
    s.add(ln('M150 67H176',11,'#4A3BD6'))
    for r in range(3):
        for c in range(3):
            x,y=62+c*46.5,112+r*37
            if c==2 and r>=1: continue
            s.add(rr(x,y,39,29,10,'fill="#FFFFFF" fill-opacity=".34"')+rr(x+1,y+1,37,27,9,'fill="none" stroke="#fff" stroke-opacity=".35" stroke-width="2"'))
    s.add(rr(155,149,39,66,12,f'fill="{s.warm(155,149,194,215)}"')); return s
def clock(small=False):
    s=Icon('clock',small)
    s.base(ci(128,128,110,f'fill="{s.g2("#9B7DFF","#3A1FC4")}"'))
    s.glass(ci(128,128,84 if not small else 78),ci(128,128,110),('#FFFFFF',.95,'#DCD6FF',.74),(60,50,200,210))
    if not small:
        for a in range(0,360,90): r=math.radians(a); s.add(ln(f'M{128+66*math.sin(r):.1f} {128-66*math.cos(r):.1f}L{128+72*math.sin(r):.1f} {128-72*math.cos(r):.1f}',8,'#6B52E0',.75))
    w=15 if not small else 26
    s.add(ln('M128 128L128 80' if not small else 'M128 134V84',w,'#2A1690')+ln('M128 128L162 148' if not small else 'M128 134L164 150',w,'#2A1690')+ci(128,128 if not small else 134,12 if not small else 0,f'fill="{s.warm(116,116,140,140)}"')); return s
def cam(small=False):
    s=Icon('cam',small)
    s.base(pa('M88 40 H168 C176 40 182 44 186 50 L196 66 H208 C224 66 238 80 238 96 V188 C238 204 224 218 208 218 H48 C32 218 18 204 18 188 V96 C18 80 32 66 48 66 H60 L70 50 C74 44 80 40 88 40Z',f'fill="{s.g2("#5FD3E8","#0C5C9E")}"'))
    s.glass(ci(128,140,62),rr(18,40,220,178,30),('#FFFFFF',.92,'#CFEBFF',.62),(80,86,176,196),'#022B4A')
    s.add(ci(128,140,40 if not small else 38,f'fill="{s.grad(100,108,156,174,(0,"#1E4C9A",1),(1,"#08152F",1))}"'))
    if not small: s.add(ci(128,140,20,f'fill="{s.grad(110,122,146,158,(0,"#54D6FF",1),(1,"#2F5BFF",1))}"')+ci(114,124,8,'fill="#fff" fill-opacity=".95"'))
    s.add(ci(204,98,10 if not small else 14,f'fill="{s.warm(194,88,214,108)}"')); return s
def recorder(small=False):
    s=Icon('rec',small)
    s.base(ci(128,128,110,f'fill="{s.g2("#FF8A7A","#C3123F")}"'))
    cap=rr(94,48,68,104,34) if not small else rr(90,44,76,108,38)
    s.add(ln('M70 124 C70 160 96 182 128 182 C160 182 186 160 186 124',14 if not small else 22,'#FFFFFF',.95)+ln('M128 184V206',14 if not small else 22,'#FFFFFF',.95))
    s.glass(cap,ci(128,128,110),('#FFFFFF',.98,'#FFDDE0',.86),(94,48,162,152),'#5A0420')
    if not small: s.add(ln('M116 84H140',9,'#E03A55',.85)+ln('M116 104H140',9,'#E03A55',.6))
    return s
def search(small=False):
    s=Icon('search',small)
    s.add(ln('M172 172L220 220',40 if not small else 48,s.grad(165,165,232,232,(0,'#3A35D8',1),(1,'#1C1188',1))))
    s.base(ci(110,110,92,f'fill="{s.g2("#63C6FF","#3B3BE8",(20,20,200,200))}"'))
    if not small: s.base(ln('M78 96H146',14,'#fff',.0))
    s.glass(ci(110,110,66 if not small else 58),ci(110,110,92),('#FFFFFF',.92,'#D3EBFF',.58),(60,50,170,180))
    if not small: s.add(ln('M80 96H140',11,'#2E62E8',.85)+ln('M80 122H122',11,s.warm(76,116,126,128)))
    return s
def photos(small=False):
    s=Icon('photos',small)
    s.base(f'<g transform="rotate(-10 110 110)">{rr(22,26,170,166,34,chr(102)+"ill="+chr(34)+s.g2("#FF8FB8","#8A2BE2")+chr(34))}</g>')
    p=rr(54,62,184,166,34); s.glass(p,rr(22,26,170,166,34,'transform="rotate(-10 110 110)"'),('#FFFFFF',.92,'#EBE4FF',.62),(54,62,238,228),body=('#FFFFFF','#C7B8FF','#6A3BD8'))
    c=s.id(); s.defs.append(f'<clipPath id="{c}">{rr(70,78,152,134,22)}</clipPath>')
    s.add(f'<g clip-path="url(#{c})">{rr(70,78,152,134,0,"fill="+chr(34)+s.grad(70,78,190,212,(0,"#7CD6FF",1),(1,"#3B7BFF",1))+chr(34))}{ci(184,112,17 if not small else 24,"fill="+chr(34)+s.warm(168,96,200,128)+chr(34))}{pa("M60 220 L112 136 C117 128 127 128 132 136 L184 220Z","fill="+chr(34)+s.grad(100,130,140,215,(0,"#1C3FC4",1),(1,"#2A1690",1))+chr(34))}{pa("M130 220 L166 168 C171 161 180 161 185 168 L222 220Z","fill="+chr(34)+"#5C49F0"+chr(34)) if not small else ""}</g>'); return s
def media(small=False):
    s=Icon('media',small)
    s.base(rr(18,18,220,220,58,f'fill="{s.g2("#FF9A62","#B0189C")}"'))
    t='M100 74 C100 60 114 52 126 59 L194 113 C206 121 206 135 194 143 L126 197 C114 204 100 196 100 182Z' if not small else 'M88 66 C88 50 104 41 118 49 L202 110 C216 120 216 136 202 146 L118 207 C104 215 88 206 88 190Z'
    s.glass(pa(t),rr(18,18,220,220,58),('#FFFFFF',.99,'#FFE1EC',.86),(100,60,200,200),'#4A0440')
    if not small: s.add(ln('M62 100V156',13,'#fff',.55))
    return s
def volmixer(small=False):
    s=Icon('vol',small)
    s.base(rr(18,18,220,220,58,f'fill="{s.g2("#4FE0D0","#0A6BB8")}"'))
    for i,(x,y) in enumerate(((74,142),(128,92),(182,160))):
        s.add(ln(f'M{x} 66V190',14 if not small else 20,'#FFFFFF',.32)+ln(f'M{x} {y}V190',14 if not small else 20,'#FFFFFF',.95))
        k=rr(x-23,y-15,46,30,15) if not small else rr(x-27,y-20,54,40,18)
        s.shadow(k,rr(18,18,220,220,58),'#02304F',5,.5); s.add(k.replace('/>',f'fill="{s.warm(x-23,y-15,x+23,y+15) if i==1 else "#FFFFFF"}"/>'))
    return s
def cleanup(small=False):
    s=Icon('clean',small)
    s.add(ln('M206 34L146 116',26 if not small else 34,s.grad(206,34,140,120,(0,'#7F8BFF',1),(1,'#3B2BC8',1))))
    s.base(pa('M112 92 C122 84 134 84 144 92 L172 116 C182 125 183 137 175 146 L160 163 L95 109Z',f'fill="{s.warm(100,90,175,160)}"'))
    s.base(pa('M88 116 L156 172 C146 200 120 226 78 236 C70 238 62 234 58 228 L20 196 C14 190 15 181 23 177 C52 164 72 144 88 116Z',f'fill="{s.g2("#5BE6B4","#0A8F8A",(40,110,140,236))}"'))
    if not small: s.add(ln('M104 160 C92 178 78 192 60 204',10,'#fff',.75)+ln('M128 178 C116 198 102 210 88 218',10,'#fff',.5)+ln('M78 146 C68 160 56 172 42 182',10,'#fff',.4))
    else: s.add(ln('M108 164 C94 184 80 196 62 208',18,'#fff',.85))
    s.add(ci(214,176,15 if not small else 20,'fill="#5BE6B4"')+(ci(184,214,9,'fill="#5BE6B4" fill-opacity=".6"') if not small else '')); return s
def copy(small=False):
    s=Icon('copy',small)
    s.base(rr(20,18,142,176,32,f'fill="{s.g2("#6FA8FF","#2A2BD0")}"'))
    s.glass(rr(88,62,150,178,32),rr(20,18,142,176,32),('#FFFFFF',.90,'#D6E0FF',.62),(88,62,238,240),body=('#FFFFFF','#AEBFFF','#2B3FD8'))
    w=16 if not small else 26
    s.add(ln('M124 152H198M172 122L202 152L172 182',w,'#2B45E0'));
    if not small: s.add(ln('M124 204H154',12,s.warm(120,198,158,210)))
    return s
def admin(small=False):
    s=Icon('admin',small); n=8; pts=[]
    d=''
    for i in range(n):
        for k,(r,o) in enumerate(((78,-.30),(104,-.20),(104,.20),(78,.30))):
            a=(i+o)*2*math.pi/n-math.pi/2; d+=('M' if not d else 'L')+f'{112+r*math.cos(a):.1f} {112+r*math.sin(a):.1f}'
    gear=pa(d+'Z',f'fill="{s.g2("#8FA6C8","#33456E",(20,10,210,215))}" stroke="{s.g2("#8FA6C8","#33456E",(20,10,210,215))}" stroke-width="14" stroke-linejoin="round"')
    s.base(gear);
    if not small: s.add(ci(112,112,34,'fill="#141C33" fill-opacity=".45"'))
    p=rr(92,112,148,124,30) if not small else rr(96,108,146,132,30)
    s.glass(p,pa(d+'Z'),('#FFFFFF',.92,'#DCE6FA',.66),(92,112,240,236),'#0C1530',body=('#FFFFFF','#A9BBDD','#33456E'))
    if small: s.add(ln('M128 154H206',22,'#3A5AA8')+ln('M128 198H170',22,'#FF7A6B'))
    else: s.add(ci(120,148,8,'fill="#2FBF8F"')+ln('M144 148H210',12,'#3A5080',.9)+ci(120,176,8,'fill="#2FBF8F"')+ln('M144 176H196',12,'#3A5080',.6)+ci(120,204,8,f'fill="{s.warm(112,196,128,212)}"')+ln('M144 204H204',12,'#3A5080',.6))
    return s
def paint(small=False):
    s=Icon('paint',small)
    s.base(pa('M118 34 C58 34 16 78 16 134 C16 190 60 232 116 232 C136 232 146 220 144 204 C142 190 150 178 166 178 L190 178 C212 178 226 162 226 140 C226 78 180 34 118 34Z',f'fill="{s.grad(30,40,210,230,(0,"#FFFFFF",1),(.45,"#E9E4FF",1),(1,"#A996F2",1))}" stroke="{s.grad(30,40,210,230,(0,"#6A4BD8",.12),(1,"#4A25C8",.6))}" stroke-width="{3 if not small else 7}"'))
    R=17 if not small else 24
    for x,y,c in ((68,112,'#FF5E7A'),(112,78,'#FFB02E'),(62,164,'#2FC98F')): s.add(ci(x,y,R,f'fill="{c}"'))
    if not small: s.add(ci(106,194,17,'fill="#3B8BFF"'))
    s.shadow(ln('M214 42L142 136',30,'#000'),pa('M118 34 C58 34 16 78 16 134 C16 190 60 232 116 232 C136 232 146 220 144 204 C142 190 150 178 166 178 L190 178 C212 178 226 162 226 140 C226 78 180 34 118 34Z'),'#1A1450',8,.4)
    s.add(ln('M222 34L160 114',26 if not small else 34,s.grad(222,34,150,124,(0,'#9B7DFF',1),(1,'#4A25D8',1))))
    s.add(pa('M168 126 C160 146 140 160 112 160 C124 150 126 138 130 124 C134 108 148 102 160 110 C168 115 170 120 168 126Z',f'fill="{s.warm(112,104,170,160)}"')); return s
def snip(small=False):
    s=Icon('snip',small)
    s.base(rr(18,18,220,220,58,f'fill="{s.g2("#C58BFF","#4B1FC9")}"'))
    w=13 if not small else 20
    s.add(ln('M58 94V78C58 67 67 58 78 58H94M162 58H178C189 58 198 67 198 78V94' if not small else 'M54 98V54H98M158 54H202V98',w,'#fff',.55))
    s.add(ln('M88 82L150 160M168 82L106 160' if not small else 'M84 74L154 164M172 74L102 164',17 if not small else 26,'#FFFFFF'))
    for x in (90,166):
        s.add(ci(x,180,21 if not small else 24,f'fill="none" stroke="{s.warm(x-20,160,x+20,200)}" stroke-width="{15 if not small else 22}"'))
    s.add(ci(128,132,6 if not small else 0,'fill="#4B1FC9"')); return s
def taskmgr(small=False):
    s=Icon('task',small)
    s.base(rr(18,18,220,220,58,f'fill="{s.g2("#3FE0B0","#075E8C")}"'))
    if not small: s.glass(rr(40,130,176,84,28),rr(18,18,220,220,58),('#FFFFFF',.34,'#FFFFFF',.10),(40,130,216,214),'#02303F',.55)
    s.add(ln('M46 142H86L108 176L142 74L166 142H210' if not small else 'M42 144H84L108 182L144 72L170 144H214',16 if not small else 26,'#FFFFFF'))
    s.add(ci(142,74,15 if not small else 20,f'fill="{s.warm(127,59,157,89)}"')); return s
def setup(small=False):
    s=Icon('setup',small)
    s.base(ln('M128 38V136M84 100L128 144L172 100',38 if not small else 46,s.grad(80,30,176,150,(0,'#A88BFF',1),(.5,'#5B4BFF',1),(1,'#38BFF4',1))))
    s.base(pa('M20 152 C20 140 28 132 40 132 H70 C80 132 86 138 90 146 C96 160 110 168 128 168 C146 168 160 160 166 146 C170 138 176 132 186 132 H216 C228 132 236 140 236 152 V200 C236 220 222 234 202 234 H54 C34 234 20 220 20 200Z',f'fill="{s.g2("#6F43F2","#2A12A0",(20,130,236,236))}"'))
    s.add(rr(*((160,194,46,16,8) if not small else (140,186,68,26,13)),f'fill="{s.warm(160,194,206,210)}"')); return s

ALL=dict(aetherrs=logo,aetherfiles=files,aethertaskmgr=taskmgr,aethernotepad=notepad,aethercalc=calc,aetherclock=clock,aethersnip=snip,aetherpaint=paint,aethercam=cam,aetherrecorder=recorder,aethersearch=search,aetherphotos=photos,aethermedia=media,aethervolmixer=volmixer,aethercleanup=cleanup,aethercopy=copy,aetheradmin=admin,aethersetup=setup)

# ---- output
def start_mark():
    """The logo without its tail as Rust data: the taskbar draws it as shapes, sharp at every size."""
    k=dict(ang=6,cx=128,cy=132,W=82,Wf=104,T=-122,y=6,F=108,inner=34,g=24,soft=9,tail=False); p,_=mark_shapes(True,**k)
    q=[(n,list(p[n].simplify(.25).exterior.coords)[:-1],p[n].bounds) for n in ('tl','tr','bl','br')]
    x0,y0,x1,y1=(f(b[i] for *_,b in q) for i,f in enumerate((min,min,max,max))); f=lambda v:f'{v:.1f}'
    o=['//! The AetherRS logo for the Start button. Written by scripts/icons/make.py; do not edit by hand.','',
       '/// One pane: its outline, the two ends of its gradient, and the two colours (0xRRGGBB).',
       'pub struct Pane {','    pub outline: &\'static [(f32, f32)],','    pub from: (f32, f32),','    pub to: (f32, f32),','    pub colors: (u32, u32),','}','',
       '/// Left, top, right and bottom of the whole mark.',f'pub const BOUNDS: (f32, f32, f32, f32) = ({f(x0)}, {f(y0)}, {f(x1)}, {f(y1)});','',
       '/// The folded peak (two panes) and the two legs, in drawing order.','#[rustfmt::skip]','pub static PANES: [Pane; 4] = [']
    for n,pts,b in q:
        o.append('    Pane {'); o.append('        outline: &[')
        for i in range(0,len(pts),8): o.append('            '+' '.join(f'({f(x)}, {f(y)}),' for x,y in pts[i:i+8]))
        o+=['        ],',f'        from: ({f(b[0])}, {f(b[1])}),',f'        to: ({f(b[2])}, {f(b[3])}),',f'        colors: (0x{C[n][0][1:]}, 0x{C[n][1][1:]}),','    },']
    open(os.path.join(ROOT,'src','shell','start_mark.rs'),'w',encoding='utf-8',newline='\n').write('\n'.join(o+['];','']))
def render(svgs,cell=768,cols=6):
    """Each drawing as a transparent picture of `cell` pixels."""
    edge=next((e for e in EDGE if os.path.isfile(e)),None) or sys.exit('Microsoft Edge was not found')
    rows=(len(svgs)+cols-1)//cols
    html='<body style="margin:0">'+''.join(f'<div style="position:absolute;left:{i%cols*cell}px;top:{i//cols*cell}px;width:{cell}px;height:{cell}px">{s}</div>' for i,s in enumerate(svgs))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
        page,shot=os.path.join(d,'page.html'),os.path.join(d,'shot.png'); open(page,'w',encoding='utf-8').write(html)
        subprocess.run([edge,'--headless=new','--disable-gpu','--hide-scrollbars','--no-first-run',f'--user-data-dir={d}','--default-background-color=00000000',f'--window-size={cols*cell},{rows*cell}','--force-device-scale-factor=1',f'--screenshot={shot}','file:///'+page.replace(os.sep,'/')],timeout=120,capture_output=True)
        im=Image.open(shot).convert('RGBA'); im.load()
    return [im.crop((i%cols*cell,i//cols*cell,(i%cols+1)*cell,(i//cols+1)*cell)) for i in range(len(svgs))]
def main():
    start_mark()
    names=list(ALL); n=len(names); svg=[ALL[k](s).svg() for s in (False,True) for k in names]; im=render(svg)
    at=lambda i,s: im[i+(n if s<=24 else 0)].resize((s,s),Image.LANCZOS)
    logos,icons=os.path.join(ROOT,'assets','logo'),os.path.join(ROOT,'assets','icons'); src=os.path.join(icons,'svg'); os.makedirs(src,exist_ok=True)
    for i,k in enumerate(names):
        for s,t in ((0,''),(1,'-small')): open(os.path.join(src,f'{k}{t}.svg'),'w',encoding='utf-8',newline='\n').write(svg[i+s*n]+'\n')
        parts=[]
        for s in SIZES: b=io.BytesIO(); at(i,s).save(b,'PNG',optimize=True); parts.append((s,b.getvalue()))
        head,data,off=struct.pack('<HHH',0,1,len(parts)),b'',6+16*len(parts)
        for s,b in parts: head+=struct.pack('<BBBBHHII',s%256,s%256,0,0,1,32,len(b),off+len(data)); data+=b
        open(os.path.join(logos if k=='aetherrs' else icons,k+'.ico'),'wb').write(head+data)
    for s in (16,32,48,256): at(0,s).save(os.path.join(logos,f'aetherrs-{s}.png'),optimize=True)
    if '--sheet' in sys.argv:
        sheet=Image.new('RGBA',(6*300,3*230),(32,33,38,255))
        for i in range(n):
            x,y=i%6*300+16,i//6*230+16; sheet.alpha_composite(at(i,190),(x,y)); yy=y
            for s in (48,32,24,16): sheet.alpha_composite(at(i,s),(x+210,yy)); yy+=s+12
        sheet.convert('RGB').save(sys.argv[sys.argv.index('--sheet')+1])
    print(n,'icons written')
if __name__=='__main__': main()
