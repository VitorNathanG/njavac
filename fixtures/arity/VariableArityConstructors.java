import java.lang.reflect.Constructor;

public class VariableArityConstructors {
    static class Base {
        String text;

        Base(int... all) {
            this("ints", (Object[]) null);
            text += all.length;
        }

        Base(String first, Object... rest) {
            text = first + (rest == null ? "null" : "" + rest.length);
        }
    }

    static class Implicit extends Base {
    }

    static class Written extends Base {
        Written(Object... all) {
            super("written", all);
        }

        Written(int first) {
            super(first, 2, 3);
        }

        Written(long first) {
        }
    }

    class Inner {
        String text;

        Inner(String first, long... rest) {
            text = first + rest.length;
        }
    }

    static String flag(String name) throws ClassNotFoundException {
        Constructor constructor = Class.forName("VariableArityConstructors$" + name)
            .getDeclaredConstructors()[0];
        return " " + constructor.isVarArgs() + " " + constructor.getParameterCount();
    }

    public static void main(String[] args) throws ClassNotFoundException {
        System.out.println(new Base().text + new Base(1, 2).text + new Base("b", 1, 'c').text);
        System.out.println(new Implicit().text);
        System.out.println(new Written().text + new Written(1, "a").text);
        System.out.println(new Written(1).text + new Written(1L).text);

        int kept = args.length + 4;
        Integer boxed = 5;
        VariableArityConstructors outer = new VariableArityConstructors();
        System.out.println(outer.new Inner("i").text + outer.new Inner("i", 1, boxed).text);
        System.out.println(new Base(1, boxed) { }.text + flag("1"));
        System.out.println(new Base(new int[3]) { }.text + flag("2"));
        System.out.println(outer.new Inner("q", 1, boxed) { }.text + flag("3"));
        System.out.println(outer.new Inner("q") {
            int more = kept;

            String all() {
                return text + more;
            }
        }.all() + flag("4"));

        class Local {
            String text;

            Local(Object... all) {
                text = all.length + " " + kept;
            }
        }

        System.out.println(new Local().text + new Local(1, null).text + flag("1Local"));
        System.out.println(new Local(1, 2, 3) { }.text);
    }
}
