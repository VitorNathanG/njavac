public class CompoundPush {
    public static void main(String[] args) {
        int x = 100;
        x *= 200;
        System.out.println(x);
        x /= 1000;
        System.out.println(x);
        x <<= 33;
        System.out.println(x);
        x *= -1;
        System.out.println(x);
    }
}
