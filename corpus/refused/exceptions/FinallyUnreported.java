import java.io.IOException;

public class FinallyUnreported {
    static void read() throws IOException {
    }

    public static void main(String[] args) {
        try {
            read(); // error: NJS0001
        } finally {
            if (true) {
                return;
            }
        }
    }
}
