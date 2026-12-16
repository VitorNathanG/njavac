public class IincNegConst {
    public static void main(String[] args) {
        int x = 0;
        x -= -5;
        System.out.println(x);
        x += -5;
        System.out.println(x);
        x -= -128;
        System.out.println(x);
        x -= -129;
        System.out.println(x);
        x += -129;
        System.out.println(x);
    }
}
