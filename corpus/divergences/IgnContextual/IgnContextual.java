public class IgnContextual {
    static class v\u200Bar { // javac: error
        int value = 42;

        static class X {
            static int field = 46;
        }
    }

    static class rec\u200Bord {
        int value = 43;
    }

    static int yi\u200Beld() {
        return 44;
    }

    public static void main(String[] args) {
        v\u200Bar first = new v\u200Bar();
        rec\u200Bord second = new rec\u200Bord();
        System.out.println(first.value + " " + second.value + " " + yi\u200Beld());
        System.out.println(v\u200Bar.class);
        // Without the ignorable character, the word names no class, but a package.
        System.out.println(var.X.field + " " + v\u200Bar.X.field);
    }
}
