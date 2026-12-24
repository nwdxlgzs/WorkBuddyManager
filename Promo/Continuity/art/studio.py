"""Generate the logo and glass objects used as silent plates in HyperFrames.
Install moderngl and Pillow, and place ffmpeg on PATH. No network or app data.
"""
import os, math, pathlib, sys, subprocess as sp
import moderngl as gl
from PIL import Image
root=pathlib.Path(__file__).resolve().parent
out=root.parent/'assets'
ctx=gl.create_standalone_context(require=330)
program=ctx.program(vertex_shader='''#version 330
out vec2 uv;
void main(){ vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2); gl_Position=vec4(p*2.-1.,0.,1.); uv=p; }
''',fragment_shader=(root/'studio.frag').read_text('utf8'))
quad=ctx.vertex_array(program,[])
w,h=1920,1080
buf=ctx.simple_framebuffer((w,h),components=3);buf.use()
tracks={'mark':(0,5.2),'vault':(1,5.0),'sign':(2,5.4),'ten':(3,5.0)}
def frame(k,t,samples):
 program['shot'].value=k;program['clock'].value=float(t);program['aa'].value=samples
 quad.render(vertices=3)
 return buf.read(components=3,alignment=1)
if len(sys.argv)<2:
 for name,(k,dur) in tracks.items():
  for j,t in enumerate([0,1.05,3.75]):
   im=Image.frombytes('RGB',(w,h),frame(k,t,2));im.resize((960,540),Image.Resampling.LANCZOS).save(f'{name}{j}.png')
else:
 fps=60
 for name in sys.argv[1:]:
  k,dur=tracks[name]
  cmd=[os.environ.get('HYPERFRAMES_FFMPEG_PATH','ffmpeg'),'-v','error','-y','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-r',str(fps),'-i','-','-an','-vf','scale=out_color_matrix=bt709,format=yuv420p','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709','-c:v','libx264','-crf','12','-preset','fast','-threads','4','-g','30','-movflags','+faststart',str(out/(name+'.mp4'))]
  proc=sp.Popen(cmd,stdin=sp.PIPE)
  for j in range(round(dur*fps)):
   proc.stdin.write(frame(k,j/fps,2))
   if j%30==0:print(name,j,flush=True)
  proc.stdin.close();assert proc.wait()==0
