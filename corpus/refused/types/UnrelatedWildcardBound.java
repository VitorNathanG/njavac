import java.util.EnumSet;

public class UnrelatedWildcardBound {
    public static void main(String[] args) {
        EnumSet<? extends String> names = null; // error: NJS0001
    }
}
