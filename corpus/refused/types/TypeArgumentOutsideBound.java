import java.util.EnumSet;

public class TypeArgumentOutsideBound {
    public static void main(String[] args) {
        EnumSet<String> names = null; // error: NJS0001
    }
}
