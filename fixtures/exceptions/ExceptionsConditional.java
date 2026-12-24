public class ExceptionsConditional {
    static void run(int value) throws Throwable {
        if (value > 0) {
            throw value > 1 ? new Error("error " + value) : new IllegalStateException();
        }
        System.out.println(value);
    }

    public static void main(String[] args) throws Throwable {
        run(0);
        run(2);
    }
}
