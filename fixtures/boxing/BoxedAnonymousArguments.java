public class BoxedAnonymousArguments {
    static abstract class Base {
        String text;

        Base(Integer i) {
            text = "Integer " + i;
        }

        Base(long l, Object o) {
            text = "long " + l + " " + o;
        }

        abstract String show();
    }

    class Inner {
        String text;

        Inner(double d, Object o) {
            text = "double " + d + " " + o;
        }
    }

    public static void main(String[] args) {
        Integer one = 1;
        boolean yes = args.length == 0;
        System.out.println(new Base(1) {
            String show() {
                return text;
            }
        }.show());
        System.out.println(new Base(one, one) {
            String show() {
                return text + one;
            }
        }.show());
        System.out.println(new Base((byte) 2, yes ? 1 : "a") {
            String show() {
                return text;
            }
        }.show());
        System.out.println(new BoxedAnonymousArguments().new Inner(one, yes ? 'c' : "d") { }.text);
    }
}
