public class CatchNeverThrownOutside {
    static void open() throws java.io.IOException {
    }

    public static void main(String[] args) {
        try {
            try {
                open();
            } catch (java.io.IOException e) {
            }
        } catch (java.io.IOException e) { // error: NJS0001
        }
    }
}
