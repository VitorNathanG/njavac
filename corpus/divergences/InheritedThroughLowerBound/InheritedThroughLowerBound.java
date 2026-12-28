import inherit.Hold;

// `Texts<? super List<String>>` is a `List<String>`, which a lower bound makes a `List<Integer>`.
class Texts extends Hold.OfTexts implements Hold.Integers { // javac: error
}

// A `Num<?>` is below a type variable with the bound `Number`.
class Num extends Hold.OfNum implements Hold.AnyNumber {
}

public class InheritedThroughLowerBound {
    public static void main(String[] args) {
        Hold.Integers texts = new Texts();
        System.out.println(texts.value());
        Hold.AnyNumber num = new Num();
        try {
            System.out.println(num.value());
        } catch (ClassCastException e) {
            // The bridge casts the result, which is no `Number`.
            System.out.println("cast");
        }
    }
}
