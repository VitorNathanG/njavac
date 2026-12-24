import java.io.IOException;

public class FinallyDiscardsException {
    static void read() throws IOException {
    }

    public static void main(String[] args) {
        try {
            try {
                read();
            } finally {
                return;
            }
        } catch (IOException e) { // error: NJS0001
        }
    }
}
