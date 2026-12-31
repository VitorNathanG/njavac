public class AssertionFieldOfSuperclass {
    static class Base {
        static boolean $assertionsDisabled = true;
    }

    static class Checked extends Base { // javac: error
        static int half(int value) {
            assert value % 2 == 0 : value;
            return value / 2;
        }
    }

    public static void main(String[] args) {
        System.out.println(Checked.half(4) + " " + Checked.$assertionsDisabled);
        Checked.$assertionsDisabled = false;
        System.out.println(Checked.half(5) + " " + Base.$assertionsDisabled);
    }
}
