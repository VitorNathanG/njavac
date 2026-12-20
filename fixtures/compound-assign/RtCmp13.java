public class RtCmp13 {
    public static void main(String[] args) {
        char c = 65535;
        c++;
        System.out.println((int) c);
        --c;
        System.out.println((int) c);
        byte b = 127;
        b++;
        System.out.println(b);
        --b;
        System.out.println(b);
        short s = 32767;
        s++;
        System.out.println(s);
        --s;
        System.out.println(s);
    }
}
