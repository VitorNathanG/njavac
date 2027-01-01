import concealed.First;
import concealed.Second;

public class FieldOfInaccessiblePart {
    public static void main(String[] args) {
        System.out.println((args.length == 0 ? new First() : new Second()).size); // javac: error
    }
}
