public class RethrowSubclass {
    static void open() throws java.io.IOException {
    }

    static void run() {
        try {
            open();
        } catch (java.io.FileNotFoundException e) {
            throw e; // error: NJS0001
        } catch (java.io.IOException e) {
        }
    }
}
