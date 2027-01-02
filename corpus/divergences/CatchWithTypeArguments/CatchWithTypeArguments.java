import faults.Plain;

public class CatchWithTypeArguments {
    public static void main(String[] args) {
        try {
            throw new Plain().new Fault();
        } catch (Plain.Sub<String>.Fault e) { // error: NJS0001
            System.out.println("caught");
        }
    }
}
