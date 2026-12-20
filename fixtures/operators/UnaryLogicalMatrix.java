public class UnaryLogicalMatrix {
    public static void main(String[] args) {
        byte b = -42; short s = -1234; char c = 500; int i = -70000; long l = -5_000_000_007L; float f = -3.25f; double d = 12.75;
        boolean t = true; boolean z = false;
        System.out.println(-b); System.out.println(-s); System.out.println(-c); System.out.println(-i);
        System.out.println(-l); System.out.println(-f); System.out.println(-d); System.out.println(~b);
        System.out.println(~s); System.out.println(~c); System.out.println(~i); System.out.println(~l);
        System.out.println(!t); System.out.println(!z);
        boolean aTT = t && t; boolean aTF = t && z; boolean aFT = z && t; boolean aFF = z && z;
        System.out.println(aTT); System.out.println(aTF); System.out.println(aFT); System.out.println(aFF);
        boolean oTT = t || t; boolean oTF = t || z; boolean oFT = z || t; boolean oFF = z || z;
        System.out.println(oTT); System.out.println(oTF); System.out.println(oFT); System.out.println(oFF);
    }
}
