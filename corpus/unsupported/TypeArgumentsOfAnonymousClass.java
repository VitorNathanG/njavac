import java.util.Comparator;

public class TypeArgumentsOfAnonymousClass {
    public static void main(String[] args) {
        Comparator<String> byLength = new Comparator<String>() { // error: NJP1001
            public int compare(String a, String b) {
                return a.length() - b.length();
            }
        };
        System.out.println(byLength.compare("a", "bc"));
    }
}
