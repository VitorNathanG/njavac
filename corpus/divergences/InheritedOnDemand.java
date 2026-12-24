import java.util.HashMap.*;
class InheritedOnDemand {
    public static void main(String[] args) {
        SimpleEntry entry = null; // javac: error
        System.out.println(entry);
    }
}
