import otherarguments.Lists;

/** An array converts to an array of a type with other type arguments, as an array of raw types. */
public class ArrayOfOtherArguments {
    public static void main(String[] args) {
        System.out.println(Lists.over(Lists.ofIntegers()));
        System.out.println(Lists.compare(new Integer[] {1}));
        // The method applies without the creation of an array for its variable arity.
        System.out.println(Lists.all(Lists.ofIntegers()));
    }
}
