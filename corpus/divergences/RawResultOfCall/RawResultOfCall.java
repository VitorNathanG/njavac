import rawresult.Both;

/** Each type of the class `Mid` has only the raw `List` as a supertype, which is no `List<String>`. */
public class RawResultOfCall {
    static void print(Both both) {
        System.out.println(both.items()); // error: NJS0001
    }

    public static void main(String[] args) {
        print(null);
    }
}
