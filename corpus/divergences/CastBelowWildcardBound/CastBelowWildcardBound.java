import java.util.List;
import listsource.Lists;
import listsource.Source;

public class CastBelowWildcardBound {
    static Lists<String> lists(Source<? extends List<String>> source) {
        return (Lists<String>) source; // javac: error
    }

    public static void main(String[] args) {
        System.out.println(lists(new Lists<String>()) != null);
    }
}
