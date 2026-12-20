public class CastMatrix {
    public static void main(String[] args) {
        byte sb = -42; short ss = -1234; char sc = 40000; int si = -70000; long sl = -5_000_000_123L; float sf = -40000.75f; double sd = 70000.625; boolean sz = true;
        float fn = 0.0f / 0.0f; float fpi = 1.0f / 0.0f; float fni = -1.0f / 0.0f;
        double dn = 0.0 / 0.0; double dpi = 1.0 / 0.0; double dni = -1.0 / 0.0;
        System.out.println((byte) sb); System.out.println((short) sb); System.out.println((int) (char) sb); System.out.println((int) sb);
        System.out.println((long) sb); System.out.println((float) sb); System.out.println((double) sb); System.out.println((byte) ss);
        System.out.println((short) ss); System.out.println((int) (char) ss); System.out.println((int) ss); System.out.println((long) ss);
        System.out.println((float) ss); System.out.println((double) ss); System.out.println((byte) sc); System.out.println((short) sc);
        System.out.println((int) (char) sc); System.out.println((int) sc); System.out.println((long) sc); System.out.println((float) sc);
        System.out.println((double) sc); System.out.println((byte) si); System.out.println((short) si); System.out.println((int) (char) si);
        System.out.println((int) si); System.out.println((long) si); System.out.println((float) si); System.out.println((double) si);
        System.out.println((byte) sl); System.out.println((short) sl); System.out.println((int) (char) sl); System.out.println((int) sl);
        System.out.println((long) sl); System.out.println((float) sl); System.out.println((double) sl); System.out.println((byte) sf);
        System.out.println((short) sf); System.out.println((int) (char) sf); System.out.println((int) sf); System.out.println((long) sf);
        System.out.println((float) sf); System.out.println((double) sf); System.out.println((byte) sd); System.out.println((short) sd);
        System.out.println((int) (char) sd); System.out.println((int) sd); System.out.println((long) sd); System.out.println((float) sd);
        System.out.println((double) sd); System.out.println((boolean) sz); System.out.println((int) fn); System.out.println((long) fn);
        System.out.println((double) fn); System.out.println((int) fpi); System.out.println((long) fni); System.out.println((int) dn);
        System.out.println((long) dn); System.out.println((float) dn); System.out.println((int) dpi); System.out.println((long) dni);
    }
}
