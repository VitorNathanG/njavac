import base.Open;
import user.Wide;

public class InterfaceMethodPackages implements Wide {
    public static void main(String[] args) {
        InterfaceMethodPackages value = new InterfaceMethodPackages();
        System.out.println(value.all());
        System.out.println(Open.label(value) + " " + value.name());
    }
}
