import beside.Values;

public class DefaultMethodBesideClassMethod {
    public static void main(String[] args) {
        Object name = Values.named().get().name("a");
        System.out.println(name);
    }
}
