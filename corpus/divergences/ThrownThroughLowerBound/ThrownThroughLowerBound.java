import java.io.IOException;
import thrownbelow.Tasks;

public class ThrownThroughLowerBound {
    public static void main(String[] args) {
        // The wildcard makes `IOException` a subtype of `TimeoutException`, which the other
        // inherited method throws.
        try {
            Tasks.source().both().run();
        } catch (IOException e) { // javac: error
            System.out.println("not reached");
        }
    }
}
