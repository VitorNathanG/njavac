public class CompoundBitShiftMatrix {
    public static void main(String[] args) {
        byte ib = -53; short is = -12345; char ic = 0x8a55; int ii = -0x1234_5679; long il = -5_000_000_009L;
        byte rb = 0x5a; short rs = 0x1357; char rc = 0x0f3c; int ri = 0x0f0f_015b; long rl = 0x1_0f0f_015bL;
        byte sb = 3; short ss = 5; char sc = 2; int si = 4; long sl = 0x1_0000_0023L;
        byte hb = 25; short hs = 27; char hc = 29; int hi = 26; long hl = 0x2_0000_0039L;
        byte tb; short ts; char tc; int ti; long tl;
        boolean zt = true; boolean zf = false; boolean tz;
        tb=ib; tb&=rb; System.out.println(tb); tb=ib; tb&=rs; System.out.println(tb); tb=ib; tb&=rc; System.out.println(tb); tb=ib; tb&=ri; System.out.println(tb); tb=ib; tb&=rl; System.out.println(tb);
        ts=is; ts&=rb; System.out.println(ts); ts=is; ts&=rs; System.out.println(ts); ts=is; ts&=rc; System.out.println(ts); ts=is; ts&=ri; System.out.println(ts); ts=is; ts&=rl; System.out.println(ts);
        tc=ic; tc&=rb; System.out.println((int) tc); tc=ic; tc&=rs; System.out.println((int) tc); tc=ic; tc&=rc; System.out.println((int) tc); tc=ic; tc&=ri; System.out.println((int) tc); tc=ic; tc&=rl; System.out.println((int) tc);
        ti=ii; ti&=rb; System.out.println(ti); ti=ii; ti&=rs; System.out.println(ti); ti=ii; ti&=rc; System.out.println(ti); ti=ii; ti&=ri; System.out.println(ti); ti=ii; ti&=rl; System.out.println(ti);
        tl=il; tl&=rb; System.out.println(tl); tl=il; tl&=rs; System.out.println(tl); tl=il; tl&=rc; System.out.println(tl); tl=il; tl&=ri; System.out.println(tl); tl=il; tl&=rl; System.out.println(tl);
        tb=ib; tb|=rb; System.out.println(tb); tb=ib; tb|=rs; System.out.println(tb); tb=ib; tb|=rc; System.out.println(tb); tb=ib; tb|=ri; System.out.println(tb); tb=ib; tb|=rl; System.out.println(tb);
        ts=is; ts|=rb; System.out.println(ts); ts=is; ts|=rs; System.out.println(ts); ts=is; ts|=rc; System.out.println(ts); ts=is; ts|=ri; System.out.println(ts); ts=is; ts|=rl; System.out.println(ts);
        tc=ic; tc|=rb; System.out.println((int) tc); tc=ic; tc|=rs; System.out.println((int) tc); tc=ic; tc|=rc; System.out.println((int) tc); tc=ic; tc|=ri; System.out.println((int) tc); tc=ic; tc|=rl; System.out.println((int) tc);
        ti=ii; ti|=rb; System.out.println(ti); ti=ii; ti|=rs; System.out.println(ti); ti=ii; ti|=rc; System.out.println(ti); ti=ii; ti|=ri; System.out.println(ti); ti=ii; ti|=rl; System.out.println(ti);
        tl=il; tl|=rb; System.out.println(tl); tl=il; tl|=rs; System.out.println(tl); tl=il; tl|=rc; System.out.println(tl); tl=il; tl|=ri; System.out.println(tl); tl=il; tl|=rl; System.out.println(tl);
        tb=ib; tb^=rb; System.out.println(tb); tb=ib; tb^=rs; System.out.println(tb); tb=ib; tb^=rc; System.out.println(tb); tb=ib; tb^=ri; System.out.println(tb); tb=ib; tb^=rl; System.out.println(tb);
        ts=is; ts^=rb; System.out.println(ts); ts=is; ts^=rs; System.out.println(ts); ts=is; ts^=rc; System.out.println(ts); ts=is; ts^=ri; System.out.println(ts); ts=is; ts^=rl; System.out.println(ts);
        tc=ic; tc^=rb; System.out.println((int) tc); tc=ic; tc^=rs; System.out.println((int) tc); tc=ic; tc^=rc; System.out.println((int) tc); tc=ic; tc^=ri; System.out.println((int) tc); tc=ic; tc^=rl; System.out.println((int) tc);
        ti=ii; ti^=rb; System.out.println(ti); ti=ii; ti^=rs; System.out.println(ti); ti=ii; ti^=rc; System.out.println(ti); ti=ii; ti^=ri; System.out.println(ti); ti=ii; ti^=rl; System.out.println(ti);
        tl=il; tl^=rb; System.out.println(tl); tl=il; tl^=rs; System.out.println(tl); tl=il; tl^=rc; System.out.println(tl); tl=il; tl^=ri; System.out.println(tl); tl=il; tl^=rl; System.out.println(tl);
        tz=zt; tz&=zf; System.out.println(tz); tz|=zt; System.out.println(tz); tz|=zt; System.out.println(tz); tz^=zt; System.out.println(tz);
        tb=ib; tb<<=sb; System.out.println(tb); tb=ib; tb<<=ss; System.out.println(tb); tb=ib; tb<<=sc; System.out.println(tb); tb=ib; tb<<=si; System.out.println(tb); tb=ib; tb<<=sl; System.out.println(tb);
        ts=is; ts<<=sb; System.out.println(ts); ts=is; ts<<=ss; System.out.println(ts); ts=is; ts<<=sc; System.out.println(ts); ts=is; ts<<=si; System.out.println(ts); ts=is; ts<<=sl; System.out.println(ts);
        tc=ic; tc<<=sb; System.out.println((int) tc); tc=ic; tc<<=ss; System.out.println((int) tc); tc=ic; tc<<=sc; System.out.println((int) tc); tc=ic; tc<<=si; System.out.println((int) tc); tc=ic; tc<<=sl; System.out.println((int) tc);
        ti=ii; ti<<=sb; System.out.println(ti); ti=ii; ti<<=ss; System.out.println(ti); ti=ii; ti<<=sc; System.out.println(ti); ti=ii; ti<<=si; System.out.println(ti); ti=ii; ti<<=sl; System.out.println(ti);
        tl=il; tl<<=sb; System.out.println(tl); tl=il; tl<<=ss; System.out.println(tl); tl=il; tl<<=sc; System.out.println(tl); tl=il; tl<<=si; System.out.println(tl); tl=il; tl<<=sl; System.out.println(tl);
        tb=ib; tb>>=sb; System.out.println(tb); tb=ib; tb>>=ss; System.out.println(tb); tb=ib; tb>>=sc; System.out.println(tb); tb=ib; tb>>=si; System.out.println(tb); tb=ib; tb>>=sl; System.out.println(tb);
        ts=is; ts>>=sb; System.out.println(ts); ts=is; ts>>=ss; System.out.println(ts); ts=is; ts>>=sc; System.out.println(ts); ts=is; ts>>=si; System.out.println(ts); ts=is; ts>>=sl; System.out.println(ts);
        tc=ic; tc>>=sb; System.out.println((int) tc); tc=ic; tc>>=ss; System.out.println((int) tc); tc=ic; tc>>=sc; System.out.println((int) tc); tc=ic; tc>>=si; System.out.println((int) tc); tc=ic; tc>>=sl; System.out.println((int) tc);
        ti=ii; ti>>=sb; System.out.println(ti); ti=ii; ti>>=ss; System.out.println(ti); ti=ii; ti>>=sc; System.out.println(ti); ti=ii; ti>>=si; System.out.println(ti); ti=ii; ti>>=sl; System.out.println(ti);
        tl=il; tl>>=sb; System.out.println(tl); tl=il; tl>>=ss; System.out.println(tl); tl=il; tl>>=sc; System.out.println(tl); tl=il; tl>>=si; System.out.println(tl); tl=il; tl>>=sl; System.out.println(tl);
        tb=ib; tb>>>=hb; System.out.println(tb); tb=ib; tb>>>=hs; System.out.println(tb); tb=ib; tb>>>=hc; System.out.println(tb); tb=ib; tb>>>=hi; System.out.println(tb); tb=ib; tb>>>=hl; System.out.println(tb);
        ts=is; ts>>>=hb; System.out.println(ts); ts=is; ts>>>=hs; System.out.println(ts); ts=is; ts>>>=hc; System.out.println(ts); ts=is; ts>>>=hi; System.out.println(ts); ts=is; ts>>>=hl; System.out.println(ts);
        tc=ic; tc>>>=sb; System.out.println((int) tc); tc=ic; tc>>>=ss; System.out.println((int) tc); tc=ic; tc>>>=sc; System.out.println((int) tc); tc=ic; tc>>>=si; System.out.println((int) tc); tc=ic; tc>>>=sl; System.out.println((int) tc);
        ti=ii; ti>>>=sb; System.out.println(ti); ti=ii; ti>>>=ss; System.out.println(ti); ti=ii; ti>>>=sc; System.out.println(ti); ti=ii; ti>>>=si; System.out.println(ti); ti=ii; ti>>>=sl; System.out.println(ti);
        tl=il; tl>>>=sb; System.out.println(tl); tl=il; tl>>>=ss; System.out.println(tl); tl=il; tl>>>=sc; System.out.println(tl); tl=il; tl>>>=si; System.out.println(tl); tl=il; tl>>>=sl; System.out.println(tl);
    }
}
