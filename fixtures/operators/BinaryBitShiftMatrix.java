public class BinaryBitShiftMatrix {
    public static void main(String[] args) {
        byte lb = -53; short ls = -12345; char lc = 0x8a55; int li = -0x1234_5679; long ll = -5_000_000_009L;
        byte rb = 0x5a; short rs = 0x1357; char rc = 0x0f3c; int ri = 0x0f0f_0055; long rl = 0x1_0f0f_0055L;
        byte sb = 5; short ss = 7; char sc = 3; int si = 5; long sl = 0x1_0000_0025L;
        boolean zt = true; boolean zf = false;
        System.out.println(lb & rb); System.out.println(lb & rs); System.out.println(lb & rc); System.out.println(lb & ri); System.out.println(lb & rl);
        System.out.println(ls & rb); System.out.println(ls & rs); System.out.println(ls & rc); System.out.println(ls & ri); System.out.println(ls & rl);
        System.out.println(lc & rb); System.out.println(lc & rs); System.out.println(lc & rc); System.out.println(lc & ri); System.out.println(lc & rl);
        System.out.println(li & rb); System.out.println(li & rs); System.out.println(li & rc); System.out.println(li & ri); System.out.println(li & rl);
        System.out.println(ll & rb); System.out.println(ll & rs); System.out.println(ll & rc); System.out.println(ll & ri); System.out.println(ll & rl);
        System.out.println(lb | rb); System.out.println(lb | rs); System.out.println(lb | rc); System.out.println(lb | ri); System.out.println(lb | rl);
        System.out.println(ls | rb); System.out.println(ls | rs); System.out.println(ls | rc); System.out.println(ls | ri); System.out.println(ls | rl);
        System.out.println(lc | rb); System.out.println(lc | rs); System.out.println(lc | rc); System.out.println(lc | ri); System.out.println(lc | rl);
        System.out.println(li | rb); System.out.println(li | rs); System.out.println(li | rc); System.out.println(li | ri); System.out.println(li | rl);
        System.out.println(ll | rb); System.out.println(ll | rs); System.out.println(ll | rc); System.out.println(ll | ri); System.out.println(ll | rl);
        System.out.println(lb ^ rb); System.out.println(lb ^ rs); System.out.println(lb ^ rc); System.out.println(lb ^ ri); System.out.println(lb ^ rl);
        System.out.println(ls ^ rb); System.out.println(ls ^ rs); System.out.println(ls ^ rc); System.out.println(ls ^ ri); System.out.println(ls ^ rl);
        System.out.println(lc ^ rb); System.out.println(lc ^ rs); System.out.println(lc ^ rc); System.out.println(lc ^ ri); System.out.println(lc ^ rl);
        System.out.println(li ^ rb); System.out.println(li ^ rs); System.out.println(li ^ rc); System.out.println(li ^ ri); System.out.println(li ^ rl);
        System.out.println(ll ^ rb); System.out.println(ll ^ rs); System.out.println(ll ^ rc); System.out.println(ll ^ ri); System.out.println(ll ^ rl);
        System.out.println(zt & zf); System.out.println(zf | zt); System.out.println(zt | zt); System.out.println(zt ^ zt);
        System.out.println(lb << sb); System.out.println(lb << ss); System.out.println(lb << sc); System.out.println(lb << si); System.out.println(lb << sl);
        System.out.println(ls << sb); System.out.println(ls << ss); System.out.println(ls << sc); System.out.println(ls << si); System.out.println(ls << sl);
        System.out.println(lc << sb); System.out.println(lc << ss); System.out.println(lc << sc); System.out.println(lc << si); System.out.println(lc << sl);
        System.out.println(li << sb); System.out.println(li << ss); System.out.println(li << sc); System.out.println(li << si); System.out.println(li << sl);
        System.out.println(ll << sb); System.out.println(ll << ss); System.out.println(ll << sc); System.out.println(ll << si); System.out.println(ll << sl);
        System.out.println(lb >> sb); System.out.println(lb >> ss); System.out.println(lb >> sc); System.out.println(lb >> si); System.out.println(lb >> sl);
        System.out.println(ls >> sb); System.out.println(ls >> ss); System.out.println(ls >> sc); System.out.println(ls >> si); System.out.println(ls >> sl);
        System.out.println(lc >> sb); System.out.println(lc >> ss); System.out.println(lc >> sc); System.out.println(lc >> si); System.out.println(lc >> sl);
        System.out.println(li >> sb); System.out.println(li >> ss); System.out.println(li >> sc); System.out.println(li >> si); System.out.println(li >> sl);
        System.out.println(ll >> sb); System.out.println(ll >> ss); System.out.println(ll >> sc); System.out.println(ll >> si); System.out.println(ll >> sl);
        System.out.println(lb >>> sb); System.out.println(lb >>> ss); System.out.println(lb >>> sc); System.out.println(lb >>> si); System.out.println(lb >>> sl);
        System.out.println(ls >>> sb); System.out.println(ls >>> ss); System.out.println(ls >>> sc); System.out.println(ls >>> si); System.out.println(ls >>> sl);
        System.out.println(lc >>> sb); System.out.println(lc >>> ss); System.out.println(lc >>> sc); System.out.println(lc >>> si); System.out.println(lc >>> sl);
        System.out.println(li >>> sb); System.out.println(li >>> ss); System.out.println(li >>> sc); System.out.println(li >>> si); System.out.println(li >>> sl);
        System.out.println(ll >>> sb); System.out.println(ll >>> ss); System.out.println(ll >>> sc); System.out.println(ll >>> si); System.out.println(ll >>> sl);
    }
}
