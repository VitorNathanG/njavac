public class ExceptionsCatch {
    static int calls;

    static int fail(int kind) {
        calls++;
        int[] values = {1, 2};
        Object text = "text";
        String none = null;
        switch (kind) {
            case 0:
                return values[kind] / (kind - kind);
            case 1:
                return values[kind + 1];
            case 2:
                return none.length();
            case 3:
                return ((Integer) text).intValue();
            case 4:
                return new int[kind - 5].length;
            case 5:
                throw new IllegalStateException("five");
            case 6:
                throw new Error("six");
            default:
                return kind;
        }
    }

    static String describe(int kind) {
        String result = "start";
        try {
            result = "value " + fail(kind) + (kind > 7 ? " large" : " small");
        } catch (ArithmeticException e) {
            result += ", " + e.getMessage();
        } catch (ArrayIndexOutOfBoundsException | NegativeArraySizeException e) {
            RuntimeException common = e;
            result += ", array " + common.getMessage();
        } catch (NullPointerException e) {
            result += ", null";
        } catch (final RuntimeException e) {
            result += ", " + (e instanceof ClassCastException ? "cast" : e.toString());
        } catch (Throwable e) {
            e = new Exception("replaced", e);
            result += ", " + e.getMessage() + " " + e.getCause().getMessage();
        }
        return result;
    }

    static int depth;

    static void recurse() {
        depth++;
        recurse();
    }

    public static void main(String[] args) {
        for (int kind = 0; kind < 9; kind++) {
            System.out.println(describe(kind));
        }
        try {
            recurse();
        } catch (StackOverflowError e) {
            System.out.println(depth > 100);
        }
        try {
        } catch (RuntimeException e) {
            System.out.println("never");
        }
        System.out.println(calls);
    }
}
