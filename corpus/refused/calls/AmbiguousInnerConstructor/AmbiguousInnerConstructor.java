import java.util.ArrayList;
import parts.Crate;

public class AmbiguousInnerConstructor {
    public static void main(String[] args) {
        Crate crate = new Crate();
        crate.new Item(new ArrayList(), 1);
        crate.new Item(new ArrayList(), "one"); // error: NJS0001
    }
}
