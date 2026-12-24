public class TraceThroughAccessor {
    static class Parser {
        int parse(String text) {
            throw new IllegalStateException(text);
        }
    }

    static
    class Strict extends Parser {
        class Inner {
            int run() {
                return Strict
                        .super
                        .parse(
                                "text");
            }
        }
    }

    public static void main(String[] args) {
        new Strict().new Inner().run();
    }
}
