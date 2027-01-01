import unrelatedarguments.Overloads;

/** Both methods apply, and neither parameter type is a subtype of the other one. */
public class ArraysOfUnrelatedArguments {
    public static void main(String[] args) {
        System.out.println(Overloads.pick(Overloads.ofIntegers())); // error: NJS0001
    }
}
