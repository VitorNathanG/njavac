public class IincWideBoundary {
    public static void main(String[] args) {
        int x = 0;
        x += 32767;
        System.out.println(x);
        x += 32768;
        System.out.println(x);
        x -= 32768;
        System.out.println(x);
        x -= 32769;
        System.out.println(x);
    }
}
