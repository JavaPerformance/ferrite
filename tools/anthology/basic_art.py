#!/usr/bin/env python3
"""Build the seven BASIC games' original 256-by-64 title engravings and tile art."""
from pathlib import Path
from math import sin, cos, pi
from PIL import Image, ImageDraw
ROOT = Path(__file__).resolve().parents[2]
GAMES = [
("wick-and-wicker","Wick and Wicker", "SHEPHERD THE MOTH FLOCK", "LIGHT THE NEXT SAFE WINDOW.", "LEAD SIX MOTHS TO THE WICK.", "O/P WINDOW    SPACE TURN LURE", "Q RING THE BELL AND RELEASE", "SIX WICKS ALIGHT","DUSK TOOK THE FLOCK"),
("chordsmiths-bench","Chordsmith's Bench","THE CLOCK HAS LOST ITS TUNE","COMPARE THE BRASS TEETH TO", "THE SCORE. FORGE THE BAD NOTES.", "O/P TOOTH  Q/A TUNE  SPACE PLAY", "MATCH EIGHT BEFORE WIND ENDS", "THE CLOCK SINGS AGAIN","THE SPRING UNWOUND"),
("cuttings-at-noon","Cuttings at Noon","THREE FLOWERS BEFORE NOON","GRAFT THE THREE COLOURED SAP", "LINES FROM ROOTS TO BLOSSOMS.", "O/P COLUMN  Q/A SAP ROW", "SPACE GRAFT OR PRUNE A JOINT", "THE NOON GARDEN BLOOMS","THE CUTTINGS DRIED"),
("threadbare-theatre","Threadbare Theatre","A SHADOW PLAY IN THREE ACTS","MATCH THE TWO PUPPETS TO THE", "SHADOWS ABOVE BEFORE CURTAIN.", "O/P JOINT  Q/A PULL OR SLACK", "SPACE PRESENT THE TABLEAU", "STANDING OVATION","CURTAIN ON THE WRONG SCENE"),
("parcel-of-seconds","Parcel of Seconds","ONE PARCEL / FOUR COURIERS","REACH THE GOLD DEPOT. RIVALS", "MOVE AS YOU DO. BUY A MOVE.", "O/P HEAD WEST/EAST  Q/A N/S", "SPACE BANK A TWO-SECOND BID", "DELIVERED WITH SECONDS LEFT","THE MAIL CLOCK EXPIRED"),
("the-kiln-ledger","The Kiln Ledger","TWELVE POTS / ONE FIRING","MATCH EACH GLAZE TO ITS HEAT.", "INSPECT, TRADE, THEN FIRE.", "O/P POT  Q GLAZE  A HEAT BAND", "SPACE FIRE THE SELECTED SHELF", "THE COMMISSIONS ARE SEALED","THE KILN LOST ITS ORDERS"),
("an-acre-of-glass","An Acre of Glass","EIGHTY BEDS BENEATH THE GLASS","TURN THE PANES AND ALIGN THE", "SUN TO EVERY PLANTING BAND.", "O/P ROOF PANE   Q TURN COLOUR", "A ROTATE FRAME   SPACE GROW", "AN ACRE IN FULL FLOWER","THE SEEDLINGS SCORCHED")]
# Each eight-byte value is one hand-authored tile, read from top to bottom.
TILES = [
["0000000000000000","8142241818244281","183c7e7e7e3c1800","18183c7e7e7e3c18","813c7edb7e3c8100","00183c7e3c180000","7e4242424242427e","7e424a52524a427e","ff818199998181ff","3c4242999942423c"],
["0000000000000000","183c3c18183c3c18","6642241818244266","1818181818181818","181818ff18181818","1818ff1818ff1818","18ff18ff18ff1818","ff18ff18ff18ff18","ffff18ff18ff18ff","ffff18ffff18ffff","ffffffff18ffffff","ffffffffff18ffff"],
["0000000000000000","1818181818181818","000000ffff000000","181818f8f8000000","1818181f1f000000","000000f8f8181818","0000001f1f181818","00183c7e3c180000","2442187e183c1818","00183c7edb181818","ff818181818181ff","0000000000000000"],
["0000000000000000","1818181818181818","0102040810204080","8040201008040201","000000ffff000000","183c7e7e3c3c1800","3c7e5a7e3c181818","00183c7edb3c1800","1010387cfed61010","18181818183c7e00"],
["0000000000000000","ff818181818181ff","0000000000000000","183c7e5a7e182442","183c7e7e183c2424","3c42bda5a5bd423c","ff81a59999a581ff","8040201008040201","ff819db5bd8181ff","3c4299bda599423c"],
["0000000000000000","183c183c7e7e3c18","3c18183c7e7e7e3c","7e3c187e7e7e3c18","183c3c7e7e3c3c18","0018245a7e7e7e3c","7e427e425a5a423c","00183c7edb7e3c18","ff818181818181ff","ff8181bda5bd81ff"],
["0000000000000000","8142241818244281","8040201008040201","0102040810204080","0018007e183c1818","00183c7edb18183c","1818663c7e3c1818","3c7e5a7e3c18183c","ff81bda5a5bd81ff","ff818199998181ff"]]
PALETTES=[[6,5,3],[6,4,7],[4,6,3],[3,7,6],[5,7,6],[2,6,7],[4,5,6]]
def gear(d,x,y,r,n):
    points=[]
    for i in range(n*4):
        a=i*2*pi/(n*4);rr=r if i%4 in (1,2) else r-3
        points.append((x+cos(a)*rr,y+sin(a)*rr))
    d.polygon(points,outline=1)
    d.ellipse((x-r+6,y-r+6,x+r-6,y+r-6),outline=1)
    for i in range(6):
        a=i*pi/3;d.line((x,y,x+cos(a)*(r-5),y+sin(a)*(r-5)),fill=1,width=2)
def poster(k):
    im=Image.new('1',(256,64)); d=ImageDraw.Draw(im)
    if k==0:
        for n in range(38):
            x=(n*61+3)%251;y=(n*17+2)%34;d.point((x,y),1)
        d.ellipse((193,5,218,30),fill=1);d.ellipse((187,1,211,25),fill=0)
        for i in range(7):
            x=i*40-8;y=29+(i*11)%16
            d.polygon([(x,64),(x,y+11),(x+13,y),(x+31,y+11),(x+31,64)],outline=1)
            d.rectangle((x+10,y+17,x+16,y+26),fill=1)
        for x,y in [(35,13),(75,21),(114,8),(150,19)]:
            d.polygon([(x-5,y-3),(x,y),(x+5,y-4),(x+4,y+2),(x,y+1),(x-3,y+3)],fill=1)
    elif k==1:
        for x,y,r,n in [(22,48,29,13),(62,20,19,11),(109,40,34,17),(165,23,24,12),(217,40,34,14)]:
            gear(d,x,y,r,n)
        d.line((0,61,255,61),fill=1,width=2)
    elif k==2:
        for i in range(10):
            x=i*27+5; h=13+(i*9)%26
            d.line((x,63,x+3,h),fill=1,width=2)
            for n in range(3):
                y=h+n*8;d.polygon([(x+2,y+7),(x-8,y),(x-7,y+5),(x+2,y+9)],outline=1)
            for j in range(5):
                a=j*2*pi/5;xx=x+3+cos(a)*5;yy=h+sin(a)*5;d.ellipse((xx-3,yy-3,xx+3,yy+3),outline=1)
            d.ellipse((x+1,h-2,x+6,h+3),fill=1)
        d.line((0,62,255,62),fill=1)
    elif k==3:
        for i in range(9):
            x=i*32;d.arc((x-23,-21,x+25,19),0,170,1,width=2)
        for i in range(7):
            d.line((0,i*6,27-i*3,0),fill=1);d.line((255,i*6,228+i*3,0),fill=1)
        for x,y,sz in [(79,33,1),(171,30,-1)]:
            d.ellipse((x-6,y-11,x+6,y+1),outline=1,width=2)
            d.polygon([(x,y),(x+9,y+17),(x-8,y+17)],fill=1)
            for px,py in [(x-17*sz,y+4),(x+18*sz,y-5)]:
                d.line((x,y+3,px,py),fill=1,width=3);d.line((px,0,px,py),fill=1)
            d.line((x-5,y+16,x-11,y+29),fill=1,width=3);d.line((x+6,y+15,x+12,y+29),fill=1,width=3)
    elif k==4:
        for i in range(8):
            x=i*34-4;y=14+(i*9)%20;d.rectangle((x,y,x+28,63),outline=1);d.line((x-2,y,x+14,y-8,x+30,y),fill=1)
            for j in range(3):
                for h in range(2): d.rectangle((x+3+j*8,y+5+h*10,x+6+j*8,y+10+h*10),fill=1)
        d.ellipse((97,0,143,46),fill=0,outline=1,width=2);d.line((120,4,120,23,131,28),fill=1,width=2)
    elif k==5:
        for i in range(6):
            x=i*42+6;y=10+i%3*4;d.polygon([(x+8,y),(x+24,y),(x+21,y+7),(x+27,y+14),(x+31,y+30),(x+24,54),(x+9,54),(x+2,y+30),(x+4,y+16),(x+11,y+7)],outline=1,width=2)
            for n in range(4): d.line((x+7+n*5,y+25,x+12+n*5,y+18),fill=1)
        d.rectangle((0,57,255,60),fill=1)
    else:
        for i in range(5):
            x=i*51-9;d.polygon([(x,61),(x,30),(x+29,5),(x+57,30),(x+57,61)],outline=1,width=2)
            for j in range(4):d.line((x+j*14,60,x+j*14,32-8*(j if j<3 else 1)),fill=1)
            d.line((x,44,x+57,44),fill=1)
        for i in range(18):
            x=i*15+3;y=46+i%5;d.line((x,62,x,y),fill=1);d.ellipse((x-4,y+2,x,y+5),fill=1);d.ellipse((x,y,x+4,y+3),fill=1)
    return im
def emit(label, data):
    return label+':\n'+'\n'.join('        db '+','.join(f'${v:02X}' for v in data[i:i+16]) for i in range(0,len(data),16))+'\n'
def main():
    for k,(slug,title,ribbon,rule1,rule2,keys1,keys2,win,loss) in enumerate(GAMES):
        im=poster(k);pix=im.tobytes()
        pixels=b''.join(pix[y*32:y*32+32] for line in range(8) for y in range(line,64,8))
        attrs=bytes(64+PALETTES[k][(x//7+y//3)%3] for y in range(8) for x in range(32))
        folder=ROOT/'games/anthology'/slug;folder.mkdir(parents=True,exist_ok=True)
        texts=[title.upper(),ribbon,rule1,rule2,keys1,keys2,'SPACE: KEYS   K: KEMPSTON',win,loss,'PRESS ACTION TO RETURN']
        labels=[["MOTHS ON THE PATH"],["SCORE","GEARS","WIND"],["GRAFTS LEFT","SAP FED"],["TARGET","ON STAGE","APPLAUSE TRIES"],["CLOCK","BID","DEPOT"],["BATCH","FIRED","WASTE","TRADE WITH DOWN + FIRE"],["SUN","EXPOSURES","BEDS MATCHED"]]
        texts.extend(labels[k])
        assert all(len(x)<=31 for x in texts),(slug,[(s,len(s)) for s in texts if len(s)>31])
        asm='; Original artwork. Regenerate with tools/anthology/basic_art.py.\n'
        asm+=emit('game_poster',pixels+attrs)+emit('game_tiles',bytes.fromhex(''.join(TILES[k])))
        asm+='game_text:\n        dw '+','.join(f'caption_{i}' for i in range(len(texts)))+'\n'
        asm+=''.join(f'caption_{i}: db "{t}",0\n' for i,t in enumerate(texts))
        (folder/'data.asm').write_text(asm)
if __name__=='__main__':main()
