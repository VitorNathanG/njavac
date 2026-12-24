public class InnerExceptions {
    int code = 3;

    class Failure extends Exception {
        final int found;

        Failure(int extra) {
            super("code " + (code + extra));
            found = extra;
        }

        int outerCode() {
            return code;
        }
    }

    class Resource implements AutoCloseable {
        Resource() {
            code++;
        }

        public void close() throws Failure {
            code += 10;
            throw new Failure(code);
        }
    }

    void fail(int extra) throws Failure {
        if (extra > 0) {
            throw this.new Failure(extra);
        }
    }

    String attempt(int extra) {
        try (Resource resource = new Resource()) {
            fail(extra);
            return "unreachable";
        } catch (Failure failure) {
            return failure.getMessage() + " " + failure.found + " " + failure.outerCode() + " "
                    + failure.getSuppressed().length;
        } finally {
            code *= 2;
        }
    }

    public static void main(String[] args) {
        InnerExceptions outer = new InnerExceptions();
        System.out.println(outer.attempt(0));
        System.out.println(outer.attempt(5));
        System.out.println(outer.code);
    }
}
