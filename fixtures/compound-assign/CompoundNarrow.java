public class CompoundNarrow {
    public static void main(String[] args) {
        byte b = 127;
        b += 1;
        System.out.println(b);
        short s = 32767;
        s += 1;
        System.out.println(s);
        char c = 65535;
        c += 1;
        System.out.println((int) c);
        c += 65;
        System.out.println(c);
    }
}
