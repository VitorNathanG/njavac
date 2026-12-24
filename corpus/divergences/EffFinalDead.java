import java.io.IOException;

public class EffFinalDead {
    static void rethrow() throws IOException {
        try {
            throw new IOException();
        } catch (Exception e) {
            if (false) {
                e = new Exception();
            }
            throw e; // error: NJS0001
        }
    }

    public static void main(String[] args) throws IOException {
        rethrow();
    }
}
