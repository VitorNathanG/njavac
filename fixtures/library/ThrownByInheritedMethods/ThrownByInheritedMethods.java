import java.io.IOException;
import thrown.Sources;

public class ThrownByInheritedMethods {
    // No type of one clause is a subtype of one of the other clause.
    static void withoutHandler() {
        Sources.any().run();
        Sources.two().run();
    }

    static void declared() throws IOException {
        Sources.io().run();
    }

    public static void main(String[] args) {
        withoutHandler();
        try {
            declared();
        } catch (IOException e) {
            System.out.println(e.getMessage());
        }
        try {
            Sources.above().run();
        } catch (IOException e) {
            System.out.println("above " + e.getMessage());
        }
        // `IOException` is a subtype of the thrown type variable.
        try {
            Sources.lower().run();
        } catch (IOException e) {
            System.out.println("lower " + e.getMessage());
        } catch (Exception e) {
            System.out.println("not reached");
        }
        // Both clauses have one type variable.
        try {
            Sources.same().run();
        } catch (IOException e) {
            System.out.println("same " + e.getMessage());
        }
    }
}
