from PIL import Image, ImageDraw, ImageFilter
import math,random
import numpy as np
from pathlib import Path
root=Path(__file__).resolve().parent.parent/'assets'
rng=np.random.default_rng(55)
# Pearl waves. Each ridge uses its own arclength, lighting and opacity.
w,h=2880,1620
Y,X=np.ogrid[-1:1:complex(h),-1:1:complex(w)]
x=X.astype(np.float32);y=Y.astype(np.float32)
def mix(a,b,t):return a+(b-a)*np.clip(t,0,1)[...,None]
base=np.array([251.,252.,253.],dtype=np.float32)
for flip,name in [(False,'silk'),(True,'fold')]:
 field=np.tile(base,(h,w,1));
 if not flip:
  field=mix(field,np.array([135.,214.,208.]),.81*np.exp(-1.9*((x-.77)**2+(y-.42)**2)))
  for j in range(8):
   d=y-(.76-.55*x-.33*np.sin(2.72*x-.37+j*.073)+.09*j-.22*x*x-.14*np.cos(3*x+.16*j))
   side=1/(1+np.exp(-np.clip(d*280,-20,20)))
   field=mix(field,np.array([22,126,125.]),.27*np.exp(-np.abs(d)*6)*(1-side))
   field=mix(field,np.array([254,255,255.]),.94*np.exp(-np.abs(d)*14)*side)
   field=mix(field,np.array([41,187,175.]),.11*(d>.002)*np.exp(-np.abs(d)*4))
  field=mix(field,base,.81*np.exp(-2.5*((x+.63)**2+(y+.32)**2)))
 else:
  field=mix(field,np.array([157.,214.,212.]),.86*np.exp(-2*((x+.10)**2+(y-.44)**2)))
  for j in range(8):
   d=y-(.7+x*.19-.50*np.sin((3.28+.04*j)*x+.55-j*.27)+.077*j-.76*x*x)
   side=1/(1+np.exp(-np.clip(d*250,-20,20)))
   field=mix(field,np.array([0,103,112.]),.31*np.exp(-np.abs(d)*6)*(1-side))
   field=mix(field,np.array([254,255,255.]),.94*np.exp(-np.abs(d)*9)*side)
  field=mix(field,base,.86*np.exp(-1.7*((x+.5)**2+(y+.20)**2)))
 field+=rng.normal(0,.72,size=(h,w,1));Image.fromarray(np.uint8(np.clip(field,0,255))).save(root/(name+'.jpg'),quality=96,subsampling=0,optimize=True)
w,h=2400,1350;Y,X=np.ogrid[-1:1:complex(h),-1:1:complex(w)];field=mix(np.array([5,10,21.]),np.array([42,90,137.]),np.exp(-1.85*((X-.5)**2+(Y-.60)**2)))
field=mix(field,np.array([55,160,152.]),.46*np.exp(-3*((X-.24)**2+(Y-1.3)**2)));field+=rng.normal(0,.86,size=(h,w,1));im=Image.fromarray(np.uint8(np.clip(field,0,255)));d=ImageDraw.Draw(im,'RGBA')
for i in range(1150):
 a,b=rng.uniform(0,w),rng.uniform(0,h);r=rng.uniform(.2,1.35);d.ellipse((a-r,b-r,a+r,b+r),(235,249,255,round(rng.uniform(35,171))))
im.save(root/'night.jpg',quality=96,optimize=True)
