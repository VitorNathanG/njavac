import java.util.ArrayList;
import java.util.Collection;
import java.util.List;

public class CastToOtherArguments {
    public static void main(String[] args) {
        List<String> strings = new ArrayList<String>();
        Collection<Object> objects = (Collection<Object>) strings; // error: NJS0001
    }
}
