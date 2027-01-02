import java.util.List;

public class InitializeGenericArray {
    static List<String>[][] lists = {null}; // error: NJS0001

    public static void main(String[] args) {
        System.out.println(lists.length);
    }
}
