public class NullUnboxingLines {
    static Integer none;
    static Boolean unknown;
    static Integer[] numbers = {null};
    static Integer[] nothing;
    Integer field;

    NullUnboxingLines self() {
        return this;
    }

    Integer get() {
        return field;
    }

    static int returned() {
        return
            none;
    }

    static void run(int test) {
        NullUnboxingLines o = new NullUnboxingLines();
        boolean yes = test >= 0;
        int[] array = {0};
        int i = 1;
        switch (test) {
            case 0:
                i = (yes
                    ? none
                    : numbers[0]);
                break;
            case 1:
                i = 1 +
                    none;
                break;
            case 2:
                i = o
                    .self()
                    .get();
                break;
            case 3:
                i +=
                    numbers
                    [0];
                break;
            case 4:
                o
                    .field
                    ++;
                break;
            case 5:
                o
                    .field
                    += i;
                break;
            case 6:
                if (yes &&
                    unknown) {
                    i = 2;
                }
                break;
            case 7:
                array[
                    none] = 5;
                break;
            case 8:
                i = (int)
                    none;
                break;
            case 9:
                switch (o
                    .get()) {
                }
                break;
            case 10:
                i = returned();
                break;
            case 11:
                Object[] objects = new Object[
                    o.get()];
                break;
            case 12:
                i = none =
                    numbers[0];
                break;
            case 13:
                i = yes ? nothing
                    [0] : 3;
                break;
            case 14:
                Object quotient = yes ? 1
                    / array[0] : "text";
                break;
            case 15:
                (
                    none)++;
                break;
            case 16:
                i = Math.max(
                    i,
                    none);
                break;
            default:
                Object text = "text";
                i = (int)
                    text;
        }
    }

    public static void main(String[] args) {
        for (int test = 0; test < 18; test++) {
            try {
                run(test);
            } catch (NullPointerException | ClassCastException | ArithmeticException e) {
                StackTraceElement[] trace = e.getStackTrace();
                for (int k = 0; !trace[k].getMethodName().equals("main"); k++) {
                    System.out.println(test + " " + trace[k].getMethodName() + " "
                        + trace[k].getLineNumber());
                }
            }
        }
    }
}
