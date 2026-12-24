public class RethrowAssigned {
    static void open() throws java.io.IOException {
    }

    static void run(boolean replace) throws java.io.IOException {
        try {
            open();
        } catch (Exception e) {
            if (replace) {
                e = new Exception();
            }
            throw e; // error: NJS0001
        }
    }
}
