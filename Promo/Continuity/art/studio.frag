#version 330
// An enamel body, two offset glass panes and a raised porcelain inlay.
in vec2 uv;
out vec4 color;
uniform int shot,aa;
uniform float clock;
const vec3 sky=vec3(0.965,0.971,0.982);
mat3 model;
vec3 center;
float explode, key;
mat2 rot(float a){return mat2(cos(a),sin(a),-sin(a),cos(a));}
float sat(float a){return clamp(a,0.,1.);}
float sq(float x){return x*x;}
float soft(float x){return smoothstep(0.,1.,x);}
float rr(vec2 p, vec2 h,float r){vec2 q=abs(p)-h+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
float sheet(float d,float z,float depth,float r){vec2 q=vec2(d,abs(z)-depth)+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
vec2 nearer(vec2 a,float d,float id){return a.x<d?a:vec2(d,id);}
vec2 sdf(vec3 p){
 p=model*(p-center);
 if(shot==3){
  vec2 u=p.xy;
  float one=rr(u-vec2(-.726,-.001),vec2(.152,.742),.028);
  vec2 a=vec2(-.725,.593),b=vec2(-.319,-.224);
  vec2 v=u-a;
  float flag=rr(rot(-.614)*(v-b*.5),vec2(.228,.143),.028);
  one=min(one,flag);
  float zero=rr(u-vec2(.316,0.),vec2(.572,.747),.549);
  zero=max(zero,-rr(u-vec2(.316,0.),vec2(.266,.489),.264));
  float lettering=min(one,zero);
  vec2 f=vec2(sheet(lettering,p.z,.165,.047),11.);
  return nearer(f,sheet(lettering+.012,p.z-.034,.027,.01),2.);
 }
 if(shot==1){
  float plane=rr(p.xy,vec2(1.04,.80),.208);
  float layer=0.17+explode;
  vec2 u=vec2(sheet(plane,p.z+layer*1.5,.076,.044),6.);
  u=nearer(u,sheet(plane,p.z+layer*.5,.067,.045),7.);
  u=nearer(u,sheet(plane,p.z-layer*.5,.065,.04),8.);
  u=nearer(u,sheet(plane,p.z-layer*1.5,.074,.045),9.);
  vec2 v=p.xy-vec2(0.,.01);
  float disk=length(v)-.432;
  u=nearer(u,sheet(disk,p.z-layer*1.5-.103,.041,.025),5.);
  vec2 a=v-vec2(-.218,.012),b=vec2(.148,-.143);
  float tick=length(a-b*clamp(dot(a,b)/dot(b,b),0.,1.));
  a-=b;b=vec2(.28,.29);tick=min(tick,length(a-b*clamp(dot(a,b)/dot(b,b),0.,1.)));
  u=nearer(u,sheet(tick-.042,p.z-layer*1.5-.15,.017,.013),3.);
  return u;
 }
 float base=rr(p.xy,vec2(1.),.472);
 vec2 r=vec2(sheet(base,p.z+.06,.156,.087),1.);
 r=nearer(r,sheet(base+.006,p.z+.071,.054,.013),2.);
 r=nearer(r,sheet(base+.033,p.z-.084,.063,.057),3.);
 vec2 q=p.xy-vec2(-.20,.195);
 r=nearer(r,sheet(rr(q,vec2(.462),.135),p.z-.195-explode*.40,.049,.034),4.);
 q=p.xy-vec2(.155,-.18);
 r=nearer(r,sheet(rr(q,vec2(.468),.147),p.z-.311-explode,.068,.036),5.);
 float dash=min(rr(q-vec2(0.,.089),vec2(.257,.043),.042),rr(q-vec2(-.086,-.095),vec2(.171,.043),.042));
 r=nearer(r,sheet(dash,p.z-.38-explode,.012,.008),3.);
 return r;
}
vec3 normal(vec3 p){vec2 e=vec2(.00035,0.);return normalize(vec3(sdf(p+e.xyy).x-sdf(p-e.xyy).x,sdf(p+e.yxy).x-sdf(p-e.yxy).x,sdf(p+e.yyx).x-sdf(p-e.yyx).x));}
vec3 lightbox(vec3 v){
 float a=atan(v.x,v.z)+key;
 float panel=(1.-smoothstep(.31,.38,abs(sin(a*1.9+.12*v.y))))*.85;
 float line=exp(-28.*abs(sin(a*2.4+v.y*.18-.4)));
 float horizon=smoothstep(.14,.33,v.y)*.89+(1.-smoothstep(-.68,-.28,v.y))*.72;
 float rim=exp(-10.*abs(v.y-.4*v.x-.25));
 vec3 tone=mix(vec3(.06,.145,.186),vec3(.955,1.,1.),sat(.11+panel*.8+horizon*.8));
 return tone+line*.55+rim*.32;
}
float ao(vec3 p,vec3 n){float r=0.;float z=.017;for(int i=0;i<5;i++){r+=max(0.,z-sdf(p+n*z).x)/z;z*=2.35;}return exp(-.25*r);}
float shadow(vec3 p,vec3 l){float k=1.;float t=.012;for(int i=0;i<19;i++){float d=sdf(p+l*t).x;k=min(k,3.0*d/t);t+=clamp(d,.011,.17);if(d<.0005||t>1.2)break;}return sat(k);}
vec3 shade(vec3 p,vec3 v,float id){
 vec3 n=normal(p);vec3 q=model*(p-center);vec3 r=reflect(-v,n);
 vec3 l=normalize(vec3(-.46,.81,.77));float sh=shadow(p+n*.002,l);float oc=ao(p,n);
 float fres=pow(1.-sat(dot(n,v)),3.5);vec3 refl=lightbox(r);float glint=pow(sat(dot(normalize(v+l),n)),70.);
 float diffuse=.61+.32*sat(dot(n,l))*sh+.065*n.y+.055*n.x;
 float grad=sat(.43+.42*q.y-.19*q.x);vec3 teal=mix(vec3(.004,.286,.277),vec3(.018,.737,.681),grad);
 vec3 c;float sp=.12;
 if(id==11.){
  vec3 face=mix(vec3(.005,.20,.205),vec3(.54,1.,.88),sat(grad*1.27-.13));
  float spec=exp(-sq((q.y-.48*q.x-key*1.75)*2.8));
  float side=sat((model*n).z);
  face=mix(vec3(.06,.25,.236)*refl*1.75,face,side);
  return clamp(face*(.88+.12*diffuse)+.12*refl*side+fres*.58*refl+vec3(.47,.66,.55)*spec*.57+glint*.65,0.,1.);
 }
 else if(id==1.){c=vec3(.014,.31,.305)*diffuse;sp=.46;}
 else if(id==2.){c=vec3(.84,.94,.97)*refl*.88;sp=.12;}
 else if(id==3.){c=teal*diffuse+vec3(.0,.021,.025);sp=.065;}
 else if(id==4.){c=mix(vec3(.08,.64,.58),vec3(.62,1.,.862),grad)*diffuse;sp=.19;}
 else if(id==5.){c=vec3(.973,1.,.997)*(.56+.54*diffuse);sp=.078;}
 else {float a=(id-6.)/3.;float side=dot((model*n),vec3(0.,0.,1.));
 c=mix(vec3(.01,.23,.24),vec3(.26,.91,.789),a)*(.67+grad*.48)*diffuse;
 c=mix(c,vec3(.065,.31,.34)*(.6+a),1.-sat(side+.10));sp=.15;
 float edge=abs(rr(q.xy,vec2(1.04,.80),.208)+.076);
 c+=vec3(.21,.34,.31)*exp(-220.*edge);
 if(id==9.){ c=mix(c,vec3(.008,.43,.41),1.-smoothstep(.410,.429,length(q.xy)));}
 }
 float stripe=(1.-smoothstep(.0,.24,abs(q.x-q.y*.42-key*2.45)));
 c+=stripe*vec3(.037,.061,.061);
 if(id==3.&&q.z<.16) c+=vec3(.024,.08,.068)*(1.-smoothstep(.0,.10,abs(rr(q.xy,vec2(.966),.44))));
 c=c*oc+refl*(sp+.61*fres)*(.40+.6*oc)+glint*.72+fres*vec3(.12,.22,.21);
 return clamp(c,0.,1.);
}
vec3 draw(vec2 pix){
 float t=clock;
 vec2 xy=(pix-.5)*vec2(1.77777778,-1.);
 vec3 bg=sky+(xy.y*.022+.009)*vec3(1.,1.,1.);
 float e=1.-pow(1.-sat(t/2.64),3.86);
 float x=0.,y=0.,z=0.,angle=0.,pitch=0.,roll=0.;
 float focal=2.3;float size=1.;float baseY=.34;float shadeSize=.29;float depth=1.;
 key=sin(.85*t-1.5)*.69;
 if(shot==0){
  x=mix(.12,.414,e)+.007*t; y=mix(.015,.016,e)+sin(t*1.1)*.009;
  angle=mix(-1.125,-.36,e)+t*.064; pitch=mix(-.65,.036,e)+.032*sin(1.35*t); roll=mix(.21,.086,e)-t*.021;
  size=mix(1.58,.604,e)-t*.006;
  explode=.017+.25*exp(-sq((t-1.36)/.67));
  baseY=.347;shadeSize=.31;
 }else if(shot==1){
  x=.408; y=.012+sin(t*1.4)*.014;angle=-.43-.09*cos(t*.96);pitch=.49+.16*sin(t*.83);roll=-.095+.035*t;
  size=.553;explode=.035+.263*(1.-pow(1.-sat(t/1.53),3.1))*(1.-.89*soft((t-2.77)/1.29));
  baseY=.355;shadeSize=.35;
 }else if(shot==3){
  float d=1.-pow(1.-sat(t/1.7),3.8);x=-.395;y=.052;angle=.85*(1.-d)+.24*cos(.72*t);pitch=.062*sin(t);roll=-.115*(1.-d);size=.663+.245*(1.-d);explode=0.;baseY=.236;shadeSize=.23;depth=.48;
  bg=vec3(.027,.036,.042)+vec3(.019,.057,.065)*exp(-3.*length(xy-vec2(-.54,.14)));
 }else{
  float d=1.-pow(1.-sat(t/1.85),4.);x=0.;y=.199+sin(1.2*t)*.003;angle=(-1.03*(1.-d)-.24)*cos(t*.53);pitch=-.23*(1.-d)+.025*sin(t*.84);roll=-.06*(1.-d);size=.242+.155*(1.-d);explode=.014+.5*(1.-d);baseY=-.05;shadeSize=.147;depth=.63;
 }
 model=mat3(1.);model[0].xz=rot(angle)[0];model[2].xz=rot(angle)[1];mat3 m=mat3(1.);m[1].yz=rot(pitch)[0];m[2].yz=rot(pitch)[1];model=m*model;m=mat3(1.);m[0].xy=rot(roll)[0];m[1].xy=rot(roll)[1];model=m*model;
 center=vec3(0.);
 vec2 q=xy-vec2(x,y);
 vec2 s=vec2(q.x/(shadeSize*1.26), (xy.y+baseY)/(.068*size+.012));
 if(shot!=3)bg-=depth*vec3(.21,.15,.155)*(exp(-dot(s,s)*1.42)*.71+exp(-dot(s,s)*.30)*.27);
 if(shot!=3)bg+=vec3(-.034,.009,.004)*exp(-3.8*dot(q,q)/(size*size));
 vec3 ro=vec3(0.,0.,focal*2./size);vec3 rd=normalize(vec3(q,-focal));float range=length(q)/size;
 if(range>.99)return bg;
 float dist=max(.02,ro.z-2.15);
 for(int i=0;i<88;i++){
  vec3 p=ro+rd*dist;vec2 hit=sdf(p);
  if(hit.x<.00035){return shade(p,-rd,hit.y);}
  if(dist>ro.z+2.18)break;dist+=hit.x*.91;
 }
 return bg;
}
void main(){vec3 val=vec3(0.);for(int y=0;y<aa;y++)for(int x=0;x<aa;x++)val+=draw(uv+(vec2(x,y)-.5*float(aa-1))/float(aa)/vec2(1920.,1080.));float noise=fract(52.982*fract(dot(gl_FragCoord.xy,vec2(.067111,.005837))))-.5;color=vec4(val/float(aa*aa)+noise/310.,1.);}
