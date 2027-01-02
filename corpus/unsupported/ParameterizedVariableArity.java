import java.util.List;

public class ParameterizedVariableArity {
    static int count(List<String>... lists) { // error: NJS1001
        return lists.length;
    }

    public static void main(String[] args) {
        System.out.println(count());
    }
}
