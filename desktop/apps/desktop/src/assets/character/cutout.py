from PIL import Image; import numpy as np
from scipy import ndimage as nd
src=np.asarray(Image.open(__import__('sys').argv[1]).convert('RGB')).astype(float)
mx=src.max(2)
m=mx>10
lab,n=nd.label(m); sizes=nd.sum(m,lab,range(1,n+1)); m=lab==(1+np.argmax(sizes)); m=nd.binary_fill_holes(m)
inner=nd.binary_erosion(m,iterations=4)
ref=nd.maximum_filter(np.where(inner,mx,0),size=11)
ref=np.where(ref<60, nd.maximum_filter(np.where(inner,mx,0),size=25), ref)
a=np.where(inner,1.0,np.clip(mx/np.maximum(ref,1),0,1))
a=np.where(nd.binary_dilation(m,iterations=2),a,0)
rgb=np.clip(src/np.maximum(a,1e-3)[...,None],0,255)
# face: white strokes
minc=src.min(2)
fa=np.clip((minc-20)/220,0,1)*inner
# inpaint body under face via normalized convolution
w=(fa<0.02)&inner
num=np.stack([nd.gaussian_filter(rgb[...,i]*w,12) for i in range(3)],-1); den=nd.gaussian_filter(w.astype(float),12)[...,None]
fill=num/np.maximum(den,1e-6)
body=np.where((nd.binary_dilation(fa>0.02,iterations=3))[...,None],fill,rgb)
ys,xs=np.where(a>0.01); y0,y1,x0,x1=ys.min(),ys.max(),xs.min(),xs.max()
cy,cx=(y0+y1)//2,(x0+x1)//2; half=int(max(y1-y0,x1-x0)/2)+8
sl=(slice(cy-half,cy+half),slice(cx-half,cx+half))
def save(rgbx,alpha,name,size=512):
    im=np.dstack([rgbx[sl],alpha[sl]*255]).clip(0,255).astype(np.uint8)
    Image.fromarray(im,'RGBA').resize((size,size),Image.LANCZOS).save(name,optimize=True)
save(rgb,a,'arca-character.png')
save(body,a,'arca-character-body.png')
save(np.full_like(rgb,252),fa,'arca-character-face.png')
print(y0,y1,x0,x1,half)
