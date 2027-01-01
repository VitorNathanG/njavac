import nested.Foo;
import nested.TextFoo;

public class CastToNestedArgument {
    public static void main(String[] args) {
        // A `List` of a captured type variable is not the type `List<String>`.
        TextFoo foo = (TextFoo) Foo.any(); // error: NJS0001
    }
}
