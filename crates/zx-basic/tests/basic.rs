mod common;
use common::*;

#[test]
fn hello() {
    let (rom, _) = compare("10 PRINT \"HELLO\"\n20 PRINT 1+1");
    assert_eq!(rom.text[0], "HELLO");
    assert_eq!(rom.text[1], "2");
    assert_eq!(rom.report, "0 OK, 20:1");
}

#[test]
fn print_numbers() {
    compare(
        "10 FOR a=-11 TO 12: PRINT SGN a*9^a,: NEXT a\n\
         20 PRINT 1/3,2/3,0.1,.05,1E-5,123456789,1E9,-0.5,PI,1E38,65535,65536,2^32",
    );
}

#[test]
fn print_positions() {
    compare(
        "10 PRINT AT 10,6;\"HI\";TAB 20;\"T\";AT 0,0;\"A\",\"B\",\"C\"\n\
         20 PRINT 'TAB 3;\"X\";TAB 1;\"Y\"\n\
         30 PRINT AT 21,31;\"Z\"\n\
         40 PRINT \"abc\";: PRINT \"def\"",
    );
}

#[test]
fn print_colours() {
    compare(
        "10 INK 2: PAPER 6: BRIGHT 1: CLS\n\
         20 PRINT \"perm\"; INK 4;\"temp\";PAPER 1;FLASH 1;\"x\";INVERSE 1;\"inv\"\n\
         30 PRINT INK 9;PAPER 0;\"nine\";PAPER 8;\"eight\"\n\
         40 BORDER 3: OVER 1: PRINT AT 0,0;\"OOOO\": OVER 0\n\
         50 PRINT AT 5,0; BRIGHT 8; FLASH 8;\"88\"",
    );
}

#[test]
fn scrolling() {
    compare("10 FOR i=1 TO 60: PRINT i,i*i: NEXT i");
}

#[test]
fn strings() {
    compare(
        "10 LET a$=\"HELLO WORLD\"\n\
         20 PRINT a$(2 TO 5);a$(7);a$( TO 3);a$(9 TO );LEN a$;CODE a$;CHR$ 65\n\
         30 PRINT \"abc\"(2);(\"x\"+\"yz\")(2 TO );STR$ 3.5;VAL \"2*3\";VAL$ \"\"\"q\"\"\"\n\
         40 LET a$(1 TO 5)=\"JELLY BEAN\": PRINT a$\n\
         50 LET b$=\"ab\": LET b$(2)=\"XYZ\": PRINT b$\n\
         60 PRINT \"a\"<\"b\";\"ab\"<\"a\";\"x\"=\"x\";\"\"<\"a\";(\"y\" AND 1);(\"y\" AND 0);\"|\"\n\
         70 PRINT a$(5 TO 3);\"|\";a$(12 TO 11);\"|\"",
    );
}

#[test]
fn arrays() {
    compare(
        "10 DIM a(3,4): FOR i=1 TO 3: FOR j=1 TO 4: LET a(i,j)=i*10+j: NEXT j: NEXT i\n\
         20 FOR i=1 TO 3: FOR j=1 TO 4: PRINT a(i,j);\" \";: NEXT j: PRINT : NEXT i\n\
         30 DIM b$(3,5): LET b$(1)=\"ONE\": LET b$(2)=\"TWO22X\": LET b$(3,2)=\"Q\"\n\
         40 FOR i=1 TO 3: PRINT b$(i);\"|\";b$(i,2 TO 3): NEXT i\n\
         50 DIM c$(5): LET c$=\"abcdefg\": PRINT c$;\"|\";c$(2)\n\
         60 PRINT a(3,5)",
    );
}

#[test]
fn for_next_edges() {
    compare(
        "10 FOR i=1 TO 0: PRINT \"never\": NEXT i: PRINT \"skip\"\n\
         20 FOR i=10 TO 1 STEP -3: PRINT i;: NEXT i: PRINT\n\
         30 FOR i=0 TO 1 STEP 0.1: PRINT i;\" \";: NEXT i: PRINT\n\
         40 FOR j=1 TO 3\n\
         50 PRINT j;\n\
         60 NEXT j\n\
         70 PRINT 'i;j\n\
         80 FOR k=5 TO 5: PRINT \"k\";k: NEXT k\n\
         90 NEXT z",
    );
}

#[test]
fn gosub_nesting() {
    compare(
        "10 GO SUB 100: PRINT \"back\"\n\
         20 GO SUB 200\n\
         30 STOP\n\
         100 PRINT \"in 100\": GO SUB 200: RETURN\n\
         200 PRINT \"in 200\": RETURN",
    );
}

#[test]
fn computed_goto() {
    compare(
        "10 FOR n=1 TO 3: GO SUB n*100: NEXT n\n\
         20 GO TO 1000\n\
         100 PRINT \"one\": RETURN\n\
         200 PRINT \"two\": RETURN\n\
         300 PRINT \"three\": RETURN\n\
         999 PRINT \"x\"\n\
         1005 PRINT \"end\"",
    );
}

#[test]
fn data_read_restore() {
    compare(
        "10 READ a,b$,c: PRINT a;b$;c\n\
         20 RESTORE 100: READ x: PRINT x\n\
         30 READ y,z$: PRINT y,z$\n\
         40 READ q\n\
         100 DATA 1,\"two\",3*4\n\
         110 DATA 5: DATA 6,\"seven\"",
    );
}

#[test]
fn def_fn() {
    compare(
        "10 DEF FN f(x,y)=x*y+a\n\
         20 DEF FN s$(a$,n)=a$(n TO )\n\
         30 LET a=100: PRINT FN f(2,3);\" \";FN s$(\"HELLO\",3)\n\
         40 DEF FN g()=PI\n\
         50 PRINT FN g();FN f(FN f(1,1),2)",
    );
}

#[test]
fn rnd_sequence() {
    compare("10 RANDOMIZE 42: FOR i=1 TO 20: PRINT RND;\" \";: NEXT i\n20 RANDOMIZE 1: PRINT INT (RND*100)");
}

#[test]
fn logic_ops() {
    compare(
        "10 PRINT 3 AND 5;3 AND 0;0 OR 5;3 OR 0;NOT 0;NOT 7;NOT 1=2;1=1 AND 2=2\n\
         20 PRINT -2^2;2^-1;2^3^2;-3*-2;10-2-3;100/10/5;7-3*2\n\
         30 PRINT INT -2.5;INT 2.5;ABS -3;SGN -4;SGN 0;SQR 16;INT (SQR 25+.5)",
    );
}

#[test]
fn errors_reported() {
    for p in [
        "10 PRINT x",
        "10 DIM a(5): PRINT a(6)",
        "10 RETURN",
        "10 PRINT 1/0",
        "10 PRINT CHR$ 300",
        "10 READ a",
        "10 NEXT i",
        "10 LET i=1: NEXT i",
        "10 PRINT AT 22,0;\"x\"",
        "10 INK 10",
        "10 PRINT SQR -1",
        "10 STOP",
        "10 FOR i=1 TO 0",
        "10 PRINT FN q(1)",
        "10 DEF FN f(x)=x: PRINT FN f(1,2)",
        "10 PRINT \"a\": PRINT 1: GO TO 100",
        "10 PLOT 0,176",
        "10 LET a$=\"abc\": PRINT a$(5)",
        "10 PRINT LN 0",
    ] {
        compare(p);
    }
}

#[test]
fn plot_draw_circle() {
    compare(
        "10 PLOT 10,10: DRAW 50,30: DRAW -20,40: DRAW 0,-60: DRAW -40,0\n\
         20 PLOT 128,88: DRAW 60,60,PI: DRAW -30,10,-1\n\
         30 CIRCLE 128,88,40: CIRCLE 60,120,5: CIRCLE 200,40,1: CIRCLE 30,30,0.5\n\
         40 OVER 1: CIRCLE 128,88,30: PLOT 128,88: DRAW 10,10: OVER 0\n\
         50 INK 2: PLOT INVERSE 1;128,88: DRAW INK 3;100,0,2*PI\n\
         60 PRINT POINT (10,10);POINT (11,11)",
    );
}

#[test]
fn draw_octants() {
    compare(
        "10 FOR a=0 TO 2*PI STEP PI/12: PLOT 128,88: DRAW 80*COS a,80*SIN a: NEXT a\n\
         20 FOR r=2 TO 80 STEP 7: CIRCLE 128,88,r: NEXT r",
    );
}

#[test]
fn screen_attr() {
    compare(
        "10 PRINT AT 3,4;\"Q\";AT 3,5; INVERSE 1;\"R\"\n\
         20 PRINT AT 10,0;SCREEN$ (3,4);SCREEN$ (3,5);\"|\";SCREEN$ (3,6);\"|\";ATTR (3,4);ATTR (10,0)",
    );
}

#[test]
fn peek_poke_udg() {
    compare(
        "10 FOR i=0 TO 7: POKE USR \"a\"+i,BIN 10101010: NEXT i\n\
         20 PRINT \"\\a\\b\";PEEK 23675+256*PEEK 23676;USR \"a\"\n\
         30 POKE 16384,255: PRINT PEEK 16384",
    );
}
