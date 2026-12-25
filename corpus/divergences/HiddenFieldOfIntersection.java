public class HiddenFieldOfIntersection {
    interface First {
        String NAME = "first".trim();
    }

    interface Second extends First {
    }

    static class Base implements First {
        private static String NAME = "base";
    }

    static class Left extends Base implements Second {
    }

    static class Right extends Base implements Second {
    }

    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new Left() : new Right()).NAME);
    }
}
