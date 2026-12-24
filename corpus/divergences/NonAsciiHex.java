public class NonAsciiHex {
    public static void main(String[] args) {
        String s = "\u００４１"; // error: NJL0001
        System.out.println(s + " len=" + s.length() + " hex=" + Integer.toHexString(s.charAt(0)));
    }
}
