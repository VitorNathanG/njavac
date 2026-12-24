import java.io.FileNotFoundException;
import java.io.IOException;

public class CatchSubclassOnly {
    static void open() throws IOException {
    }

    public static void main(String[] args) {
        try {
            open(); // error: NJS0001
        } catch (FileNotFoundException e) {
        }
    }
}
