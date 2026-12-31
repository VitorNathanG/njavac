public class AssertionFieldOfInterface {
    interface Flags {
        boolean $assertionsDisabled = Boolean.parseBoolean("false");
        boolean $assertionsDisabled$1 = Boolean.parseBoolean("false");
    }

    static class Checked implements Flags {
        static int half(int value) {
            assert value % 2 == 0 : value;
            return value / 2;
        }
    }

    public static void main(String[] args) {
        System.out.println(Checked.half(5));
        System.out.println(Checked.$assertionsDisabled + " " + Checked.$assertionsDisabled$1);
    }
}
