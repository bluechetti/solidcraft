# A closed, lumpy cylinder (r 15, h 20, ridges and noise) as a triangle mesh, ASCII PLY; seeded, generated, no scan.
import math, random, sys
random.seed(7)
R,H,NU,NV=15.0,20.0,180,60
def r_at(u,z): return R+1.5*math.sin(17*u)*math.cos(z/1.5)+0.8*math.cos(7*u+z/5)+random.gauss(0,0.15)
V=[];F=[]
for j in range(NV+1):
    z=H*j/NV
    for i in range(NU):
        u=2*math.pi*i/NU; r=r_at(u,z); V.append((r*math.cos(u),r*math.sin(u),z))
def vid(i,j): return j*NU+i%NU
for j in range(NV):
    for i in range(NU):
        a,b,c,d=vid(i,j),vid(i+1,j),vid(i+1,j+1),vid(i,j+1); F+=[(a,b,c),(a,c,d)]
# caps: rings shrinking to centre
for z,j0,flip in ((0.0,0,True),(H,NV,False)):
    prev=[vid(i,j0) for i in range(NU)]
    for k in range(1,15):
        f=1-k/15; ring=[]
        for i in range(NU):
            x,y,_=V[vid(i,j0)]; V.append((x*f,y*f,z+random.gauss(0,0.15))); ring.append(len(V)-1)
        for i in range(NU):
            a,b,c,d=prev[i],prev[(i+1)%NU],ring[(i+1)%NU],ring[i]
            F+=[(a,c,b),(a,d,c)] if flip else [(a,b,c),(a,c,d)]
        prev=ring
    V.append((0,0,z)); cidx=len(V)-1
    for i in range(NU):
        a,b=prev[i],prev[(i+1)%NU]; F.append((a,cidx,b) if flip else (a,b,cidx))
o=open(sys.argv[1],'w')
o.write(f"ply\nformat ascii 1.0\nelement vertex {len(V)}\nproperty float x\nproperty float y\nproperty float z\nelement face {len(F)}\nproperty list uchar int vertex_indices\nend_header\n")
for v in V: o.write("%.5f %.5f %.5f\n"%v)
for f in F: o.write("3 %d %d %d\n"%f)
